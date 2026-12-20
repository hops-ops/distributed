//! Two-player trade protocol, settlement saga, and escrow-backed auctions.
//!
//! [`TradeSession`] records ProposeOffer / LockOffer / ConfirmTrade /
//! CancelTrade. Cross-cell settlement is [`TradeSettlement`], a
//! [`SagaDefinition`] that locks inventory and holds currency on both sides
//! and compensates by unlocking and releasing. [`AuctionListing`] records
//! bids, buyout, cancel, and settlement with a configurable house fee.

#![allow(missing_docs)]

pub mod auction;
pub mod session;

pub use auction::{
    install_auction_listing, mount_auction_listing, AuctionBid, AuctionListing,
    AuctionListingState, BuyoutInput, CreateListingInput, ListingIdInput, PlaceBidInput,
    AUCTION_ACTIVE, AUCTION_CANCELLED, AUCTION_LISTING, AUCTION_SETTLED, AUCTION_SOLD, BUYOUT,
    CANCEL_LISTING, CREATE_LISTING, PLACE_BID, SETTLE_AUCTION,
};
pub use session::{
    install_trade_session, mount_trade_session, ProposeOfferInput, TradeIdInput, TradeItemLine,
    TradeItemLineInput, TradeOffer, TradeOfferInput, TradeSession, TradeSessionState, CANCEL_TRADE,
    CONFIRM_TRADE, LOCK_OFFER, PROPOSE_OFFER, TRADE_CANCELLED, TRADE_COMMITTED, TRADE_COMPLETED,
    TRADE_LOCKED, TRADE_OPEN, TRADE_SESSION, TRADE_SETTLING,
};

use std::time::Duration;

use crate::inventory::{
    GrantedItems, Inventory, InventoryTransferInput, LockItemInput, StackLineInput,
    ABORT_TRANSFER as INVENTORY_ABORT, COMMIT_TRANSFER as INVENTORY_COMMIT, FINALIZE_INCOMING,
    FINALIZE_OUTGOING, PREPARE_TRANSFER as INVENTORY_PREPARE,
    RECOVER_TRANSFER as INVENTORY_RECOVER,
};
use crate::trade::session::{
    SettlementCommitInput, COMMIT_SETTLEMENT, COMPLETE_SETTLEMENT, RESOLVE_SETTLEMENT,
};
use crate::wallet::{
    WalletTransferInput, ABORT_TRANSFER as WALLET_ABORT, COMMIT_TRANSFER as WALLET_COMMIT,
    FINALIZE_CAPTURE, FINALIZE_CREDIT, PREPARE_TRANSFER as WALLET_PREPARE,
    RECOVER_TRANSFER as WALLET_RECOVER,
};
use distributed::saga::{SagaAction, SagaCommand, SagaDefinition, SagaError, SagaStep};
use serde::{Deserialize, Serialize};

/// Settlement saga data: both players and their locked offers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TradeSettlementData {
    /// Trade id.
    pub trade_id: String,
    /// Initiator.
    pub initiator_id: String,
    /// Counterparty.
    pub counterparty_id: String,
    /// Initiator offer.
    pub initiator_offer: TradeOffer,
    /// Counterparty offer.
    pub counterparty_offer: TradeOffer,
    /// Confirmed `TradeSession` version the settlement is bound to.
    pub session_version: u64,
    /// Authoritative items prepared from the initiator inventory.
    pub initiator_locked_json: String,
    /// Authoritative items prepared from the counterparty inventory.
    pub counterparty_locked_json: String,
    /// True after `commit_session` records the durable decision.
    #[serde(default)]
    pub committed: bool,
}

/// Cross-cell trade settlement.
///
/// Prepare reserves both inventories and wallets. Commit records a durable
/// decision on the confirmed session. Finalize delivers, grants, captures,
/// and credits. Compensation before commit aborts the reservation. After
/// commit, compensation recovers each participant forward and completes the
/// session. When the commit reply is missing, compensation first resolves
/// the session: an uncommitted trade is aborted, and a committed trade
/// resumes forward recovery.
pub struct TradeSettlement;

const STEP_TIMEOUT: Duration = Duration::from_secs(15);

impl SagaDefinition for TradeSettlement {
    const SAGA_TYPE: &'static str = "game.trade_settlement";
    const REPLY_TO: &'static str = "trade-settlement";
    const TIMEOUT_COMMAND: &'static str = "trade.settlement.timeout";
    type Data = TradeSettlementData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("prepare_initiator_inventory", STEP_TIMEOUT),
            SagaStep::new("prepare_counterparty_inventory", STEP_TIMEOUT),
            SagaStep::new("reserve_counterparty_inventory", STEP_TIMEOUT),
            SagaStep::new("reserve_initiator_inventory", STEP_TIMEOUT),
            SagaStep::new("prepare_initiator_wallet", STEP_TIMEOUT),
            SagaStep::new("prepare_counterparty_wallet", STEP_TIMEOUT),
            SagaStep::new("commit_session", STEP_TIMEOUT),
            SagaStep::new("commit_initiator_inventory", STEP_TIMEOUT),
            SagaStep::new("commit_counterparty_inventory", STEP_TIMEOUT),
            SagaStep::new("commit_initiator_wallet", STEP_TIMEOUT),
            SagaStep::new("commit_counterparty_wallet", STEP_TIMEOUT),
            SagaStep::new("finalize_initiator_outgoing", STEP_TIMEOUT),
            SagaStep::new("finalize_counterparty_incoming", STEP_TIMEOUT),
            SagaStep::new("finalize_counterparty_outgoing", STEP_TIMEOUT),
            SagaStep::new("finalize_initiator_incoming", STEP_TIMEOUT),
            SagaStep::new("finalize_initiator_capture", STEP_TIMEOUT),
            SagaStep::new("finalize_counterparty_credit", STEP_TIMEOUT),
            SagaStep::new("finalize_counterparty_capture", STEP_TIMEOUT),
            SagaStep::new("finalize_initiator_credit", STEP_TIMEOUT),
            SagaStep::new("complete_session", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "prepare_initiator_inventory" => json_cmd(
                inventory_dest(&data.initiator_id),
                INVENTORY_PREPARE,
                &inventory_prepare(
                    &data.initiator_id,
                    &format!("{saga_id}:pi"),
                    saga_id,
                    &data.initiator_offer,
                    "",
                ),
            ),
            "prepare_counterparty_inventory" => json_cmd(
                inventory_dest(&data.counterparty_id),
                INVENTORY_PREPARE,
                &inventory_prepare(
                    &data.counterparty_id,
                    &format!("{saga_id}:pc"),
                    saga_id,
                    &data.counterparty_offer,
                    "",
                ),
            ),
            "reserve_counterparty_inventory" => json_cmd(
                inventory_dest(&data.counterparty_id),
                crate::inventory::RESERVE_INCOMING,
                &inventory_prepare(
                    &data.counterparty_id,
                    &format!("{saga_id}:rc"),
                    saga_id,
                    &empty_offer(),
                    &data.initiator_locked_json,
                ),
            ),
            "reserve_initiator_inventory" => json_cmd(
                inventory_dest(&data.initiator_id),
                crate::inventory::RESERVE_INCOMING,
                &inventory_prepare(
                    &data.initiator_id,
                    &format!("{saga_id}:ri"),
                    saga_id,
                    &empty_offer(),
                    &data.counterparty_locked_json,
                ),
            ),
            "prepare_initiator_wallet" => json_cmd(
                wallet_dest(&data.initiator_id),
                WALLET_PREPARE,
                &wallet_prepare(
                    &data.initiator_id,
                    &format!("{saga_id}:pwi"),
                    saga_id,
                    &data.initiator_offer,
                    &data.counterparty_offer,
                ),
            ),
            "prepare_counterparty_wallet" => json_cmd(
                wallet_dest(&data.counterparty_id),
                WALLET_PREPARE,
                &wallet_prepare(
                    &data.counterparty_id,
                    &format!("{saga_id}:pwc"),
                    saga_id,
                    &data.counterparty_offer,
                    &data.initiator_offer,
                ),
            ),
            "commit_session" => json_cmd(
                session_dest(&data.trade_id),
                COMMIT_SETTLEMENT,
                &SettlementCommitInput {
                    trade_id: data.trade_id.clone(),
                    session_version: data.session_version,
                },
            ),
            "commit_initiator_inventory" => json_cmd(
                inventory_dest(&data.initiator_id),
                INVENTORY_COMMIT,
                &inventory_ref(&data.initiator_id, &format!("{saga_id}:cii"), saga_id),
            ),
            "commit_counterparty_inventory" => json_cmd(
                inventory_dest(&data.counterparty_id),
                INVENTORY_COMMIT,
                &inventory_ref(&data.counterparty_id, &format!("{saga_id}:cic"), saga_id),
            ),
            "commit_initiator_wallet" => json_cmd(
                wallet_dest(&data.initiator_id),
                WALLET_COMMIT,
                &wallet_ref(&data.initiator_id, &format!("{saga_id}:cwi"), saga_id),
            ),
            "commit_counterparty_wallet" => json_cmd(
                wallet_dest(&data.counterparty_id),
                WALLET_COMMIT,
                &wallet_ref(&data.counterparty_id, &format!("{saga_id}:cwc"), saga_id),
            ),
            "finalize_initiator_outgoing" => json_cmd(
                inventory_dest(&data.initiator_id),
                FINALIZE_OUTGOING,
                &inventory_ref(&data.initiator_id, &format!("{saga_id}:fio"), saga_id),
            ),
            "finalize_counterparty_incoming" => json_cmd(
                inventory_dest(&data.counterparty_id),
                FINALIZE_INCOMING,
                &inventory_ref(&data.counterparty_id, &format!("{saga_id}:fci"), saga_id),
            ),
            "finalize_counterparty_outgoing" => json_cmd(
                inventory_dest(&data.counterparty_id),
                FINALIZE_OUTGOING,
                &inventory_ref(&data.counterparty_id, &format!("{saga_id}:fco"), saga_id),
            ),
            "finalize_initiator_incoming" => json_cmd(
                inventory_dest(&data.initiator_id),
                FINALIZE_INCOMING,
                &inventory_ref(&data.initiator_id, &format!("{saga_id}:fii"), saga_id),
            ),
            "finalize_initiator_capture" => json_cmd(
                wallet_dest(&data.initiator_id),
                FINALIZE_CAPTURE,
                &wallet_ref(&data.initiator_id, &format!("{saga_id}:fcap-i"), saga_id),
            ),
            "finalize_counterparty_credit" => json_cmd(
                wallet_dest(&data.counterparty_id),
                FINALIZE_CREDIT,
                &wallet_ref(&data.counterparty_id, &format!("{saga_id}:fcr-c"), saga_id),
            ),
            "finalize_counterparty_capture" => json_cmd(
                wallet_dest(&data.counterparty_id),
                FINALIZE_CAPTURE,
                &wallet_ref(&data.counterparty_id, &format!("{saga_id}:fcap-c"), saga_id),
            ),
            "finalize_initiator_credit" => json_cmd(
                wallet_dest(&data.initiator_id),
                FINALIZE_CREDIT,
                &wallet_ref(&data.initiator_id, &format!("{saga_id}:fcr-i"), saga_id),
            ),
            "complete_session" => json_cmd(
                session_dest(&data.trade_id),
                COMPLETE_SETTLEMENT,
                &SettlementCommitInput {
                    trade_id: data.trade_id.clone(),
                    session_version: data.session_version,
                },
            ),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        if data.committed {
            return recover_after_commit(step, saga_id, data);
        }
        let command = match step {
            "prepare_initiator_inventory" | "reserve_initiator_inventory" => {
                Some(SagaCommand::json(
                    inventory_dest(&data.initiator_id),
                    INVENTORY_ABORT,
                    &inventory_ref(&data.initiator_id, &format!("{saga_id}:ai"), saga_id),
                )?)
            }
            "prepare_counterparty_inventory" | "reserve_counterparty_inventory" => {
                Some(SagaCommand::json(
                    inventory_dest(&data.counterparty_id),
                    INVENTORY_ABORT,
                    &inventory_ref(&data.counterparty_id, &format!("{saga_id}:ac"), saga_id),
                )?)
            }
            "prepare_initiator_wallet" => Some(SagaCommand::json(
                wallet_dest(&data.initiator_id),
                WALLET_ABORT,
                &wallet_ref(&data.initiator_id, &format!("{saga_id}:awi"), saga_id),
            )?),
            "prepare_counterparty_wallet" => Some(SagaCommand::json(
                wallet_dest(&data.counterparty_id),
                WALLET_ABORT,
                &wallet_ref(&data.counterparty_id, &format!("{saga_id}:awc"), saga_id),
            )?),
            "commit_session" => Some(SagaCommand::json(
                session_dest(&data.trade_id),
                RESOLVE_SETTLEMENT,
                &SettlementCommitInput {
                    trade_id: data.trade_id.clone(),
                    session_version: data.session_version,
                },
            )?),
            "commit_initiator_inventory"
            | "commit_counterparty_inventory"
            | "commit_initiator_wallet"
            | "commit_counterparty_wallet"
            | "complete_session" => None,
            other => {
                return Self::action(other, saga_id, data).map(|action| match action {
                    SagaAction::Single(command) => Some(command),
                    SagaAction::FanOut(_) => None,
                })
            }
        };
        Ok(command)
    }

    fn on_step_succeeded(step: &str, _member: usize, data: &mut Self::Data, output: &[u8]) {
        let locked = outgoing_json_from_output(output);
        match step {
            "prepare_initiator_inventory" => data.initiator_locked_json = locked,
            "prepare_counterparty_inventory" => data.counterparty_locked_json = locked,
            "commit_session" => data.committed = true,
            _ => {}
        }
    }

    fn on_compensation_succeeded(
        step: &str,
        _member: usize,
        data: &mut Self::Data,
        output: &[u8],
    ) -> distributed::saga::CompensationFollowUp {
        if step != "commit_session" {
            return distributed::saga::CompensationFollowUp::Continue;
        }
        let committed = serde_json::from_slice::<crate::trade::TradeSessionState>(output)
            .map(|state| {
                state.status == crate::trade::TRADE_COMMITTED
                    || state.status == crate::trade::TRADE_COMPLETED
            })
            .unwrap_or(false);
        if committed {
            data.committed = true;
            distributed::saga::CompensationFollowUp::ResumeForward
        } else {
            distributed::saga::CompensationFollowUp::Continue
        }
    }
}

fn recover_after_commit(
    step: &str,
    saga_id: &str,
    data: &TradeSettlementData,
) -> Result<Option<SagaCommand>, SagaError> {
    // Delivery and finalization reuse the forward step's operation id.
    let original = |name: &str| -> Result<Option<SagaCommand>, SagaError> {
        match TradeSettlement::action(name, saga_id, data)? {
            SagaAction::Single(command) => Ok(Some(command)),
            SagaAction::FanOut(_) => Ok(None),
        }
    };
    let command = match step {
        "prepare_initiator_inventory" => original("complete_session")?,
        "prepare_counterparty_inventory" | "reserve_counterparty_inventory" => {
            Some(SagaCommand::json(
                inventory_dest(&data.counterparty_id),
                INVENTORY_RECOVER,
                &inventory_ref(&data.counterparty_id, &format!("{saga_id}:pc"), saga_id),
            )?)
        }
        "commit_counterparty_inventory"
        | "finalize_counterparty_incoming"
        | "finalize_counterparty_outgoing" => original(step)?,
        "reserve_initiator_inventory" => Some(SagaCommand::json(
            inventory_dest(&data.initiator_id),
            INVENTORY_RECOVER,
            &inventory_ref(&data.initiator_id, &format!("{saga_id}:pi"), saga_id),
        )?),
        "commit_initiator_inventory"
        | "finalize_initiator_outgoing"
        | "finalize_initiator_incoming" => original(step)?,
        "prepare_initiator_wallet" => Some(SagaCommand::json(
            wallet_dest(&data.initiator_id),
            WALLET_RECOVER,
            &wallet_ref(&data.initiator_id, &format!("{saga_id}:pwi"), saga_id),
        )?),
        "commit_initiator_wallet" | "finalize_initiator_capture" | "finalize_initiator_credit" => {
            original(step)?
        }
        "prepare_counterparty_wallet" => Some(SagaCommand::json(
            wallet_dest(&data.counterparty_id),
            WALLET_RECOVER,
            &wallet_ref(&data.counterparty_id, &format!("{saga_id}:pwc"), saga_id),
        )?),
        "commit_counterparty_wallet"
        | "finalize_counterparty_credit"
        | "finalize_counterparty_capture" => original(step)?,
        "complete_session" => original("complete_session")?,
        "commit_session" => None,
        _ => None,
    };
    Ok(command)
}

fn outgoing_json_from_output(output: &[u8]) -> String {
    if let Ok(receipt) =
        serde_json::from_slice::<crate::inventory::InventoryTransferReceipt>(output)
    {
        return receipt.outgoing_json;
    }
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(output) {
        if let Some(json) = value.get("outgoing_json").and_then(|v| v.as_str()) {
            return json.to_string();
        }
    }
    String::new()
}

fn json_cmd<T: Serialize>(
    destination: String,
    command: &str,
    payload: &T,
) -> Result<SagaAction, SagaError> {
    SagaCommand::json(destination, command, payload).map(Into::into)
}

fn inventory_dest(player_id: &str) -> String {
    format!("Inventory:{player_id}")
}

fn wallet_dest(player_id: &str) -> String {
    format!("Wallet:{player_id}")
}

fn session_dest(trade_id: &str) -> String {
    format!("TradeSession:{trade_id}")
}

fn empty_offer() -> TradeOffer {
    TradeOffer::default()
}

fn inventory_prepare(
    player_id: &str,
    op_id: &str,
    transfer_id: &str,
    offer: &TradeOffer,
    incoming_json: &str,
) -> InventoryTransferInput {
    let lock = lock_input(player_id, op_id, transfer_id, offer);
    InventoryTransferInput {
        player_id: player_id.into(),
        op_id: op_id.into(),
        transfer_id: transfer_id.into(),
        stacks: lock.stacks,
        instance_ids: lock.instance_ids,
        incoming_json: incoming_json.into(),
    }
}

fn inventory_ref(player_id: &str, op_id: &str, transfer_id: &str) -> InventoryTransferInput {
    InventoryTransferInput {
        player_id: player_id.into(),
        op_id: op_id.into(),
        transfer_id: transfer_id.into(),
        stacks: vec![],
        instance_ids: vec![],
        incoming_json: String::new(),
    }
}

fn wallet_prepare(
    player_id: &str,
    transaction_id: &str,
    transfer_id: &str,
    outgoing: &TradeOffer,
    incoming: &TradeOffer,
) -> WalletTransferInput {
    WalletTransferInput {
        player_id: player_id.into(),
        transaction_id: transaction_id.into(),
        transfer_id: transfer_id.into(),
        hold_currency: currency_or_gold(&outgoing.currency),
        hold_amount: outgoing.amount,
        credit_currency: currency_or_gold(&incoming.currency),
        credit_amount: incoming.amount,
    }
}

fn wallet_ref(player_id: &str, transaction_id: &str, transfer_id: &str) -> WalletTransferInput {
    WalletTransferInput {
        player_id: player_id.into(),
        transaction_id: transaction_id.into(),
        transfer_id: transfer_id.into(),
        hold_currency: "gold".into(),
        hold_amount: 0,
        credit_currency: "gold".into(),
        credit_amount: 0,
    }
}

fn currency_or_gold(currency: &str) -> String {
    if currency.is_empty() {
        "gold".into()
    } else {
        currency.into()
    }
}

fn lock_input(player_id: &str, op_id: &str, lock_id: &str, offer: &TradeOffer) -> LockItemInput {
    let mut stacks = Vec::new();
    let mut instance_ids = Vec::new();
    for line in &offer.items {
        if line.instance_id.is_empty() {
            stacks.push(StackLineInput {
                item_def_id: line.item_def_id.clone(),
                quantity: line.quantity,
                stack_cap: 0,
            });
        } else {
            instance_ids.push(line.instance_id.clone());
        }
    }
    LockItemInput {
        player_id: player_id.into(),
        op_id: op_id.into(),
        lock_id: lock_id.into(),
        stacks,
        instance_ids,
    }
}

/// Apply a confirmed trade against in-memory inventories and wallets.
/// Either both sides transfer or both holds release.
pub fn settle_trade_in_memory(
    trade_id: &str,
    initiator: &mut crate::inventory::Inventory,
    counterparty: &mut crate::inventory::Inventory,
    initiator_wallet: &mut crate::wallet::Wallet,
    counterparty_wallet: &mut crate::wallet::Wallet,
    initiator_offer: &TradeOffer,
    counterparty_offer: &TradeOffer,
) -> Result<(), String> {
    let lock_i = format!("{trade_id}:i");
    let lock_c = format!("{trade_id}:c");
    let initiator_id = initiator.player_id().to_string();
    let counterparty_id = counterparty.player_id().to_string();

    let prepared = prepare_in_memory(
        trade_id,
        initiator,
        counterparty,
        initiator_wallet,
        counterparty_wallet,
        &initiator_id,
        &counterparty_id,
        initiator_offer,
        counterparty_offer,
    );
    if let Err(err) = prepared {
        abort_in_memory(
            trade_id,
            initiator,
            counterparty,
            initiator_wallet,
            counterparty_wallet,
            &initiator_id,
            &counterparty_id,
        );
        return Err(err);
    }
    initiator.commit_transfer(&initiator_id, &format!("{trade_id}:ci"), trade_id)?;
    counterparty.commit_transfer(&counterparty_id, &format!("{trade_id}:cc"), trade_id)?;
    initiator_wallet.commit_transfer(&initiator_id, &format!("{trade_id}:cwi"), trade_id)?;
    counterparty_wallet.commit_transfer(&counterparty_id, &format!("{trade_id}:cwc"), trade_id)?;
    initiator.finalize_outgoing(&initiator_id, &format!("{trade_id}:fio"), trade_id)?;
    counterparty.finalize_incoming(&counterparty_id, &format!("{trade_id}:fci"), trade_id)?;
    counterparty.finalize_outgoing(&counterparty_id, &format!("{trade_id}:fco"), trade_id)?;
    initiator.finalize_incoming(&initiator_id, &format!("{trade_id}:fii"), trade_id)?;
    initiator_wallet.finalize_capture(&initiator_id, &format!("{trade_id}:fcap-i"), trade_id)?;
    counterparty_wallet.finalize_credit(
        &counterparty_id,
        &format!("{trade_id}:fcr-c"),
        trade_id,
    )?;
    counterparty_wallet.finalize_capture(
        &counterparty_id,
        &format!("{trade_id}:fcap-c"),
        trade_id,
    )?;
    initiator_wallet.finalize_credit(&initiator_id, &format!("{trade_id}:fcr-i"), trade_id)?;
    let _ = (lock_i, lock_c);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn prepare_in_memory(
    trade_id: &str,
    initiator: &mut Inventory,
    counterparty: &mut Inventory,
    initiator_wallet: &mut crate::wallet::Wallet,
    counterparty_wallet: &mut crate::wallet::Wallet,
    initiator_id: &str,
    counterparty_id: &str,
    initiator_offer: &TradeOffer,
    counterparty_offer: &TradeOffer,
) -> Result<(), String> {
    validate_offer_against_inventory(initiator, initiator_offer)?;
    validate_offer_against_inventory(counterparty, counterparty_offer)?;
    let initiator_locked = initiator.prepare_transfer(
        initiator_id,
        &format!("{trade_id}:pi"),
        trade_id,
        &lock_input(initiator_id, trade_id, trade_id, initiator_offer),
        &GrantedItems::default(),
    )?;
    let counterparty_locked = counterparty.prepare_transfer(
        counterparty_id,
        &format!("{trade_id}:pc"),
        trade_id,
        &lock_input(counterparty_id, trade_id, trade_id, counterparty_offer),
        &GrantedItems::default(),
    )?;
    counterparty.reserve_incoming(
        counterparty_id,
        &format!("{trade_id}:rc"),
        trade_id,
        &initiator_locked,
    )?;
    initiator.reserve_incoming(
        initiator_id,
        &format!("{trade_id}:ri"),
        trade_id,
        &counterparty_locked,
    )?;
    initiator_wallet.prepare_transfer(&crate::wallet::WalletTransferInput {
        player_id: initiator_id.into(),
        transaction_id: format!("{trade_id}:pwi"),
        transfer_id: trade_id.into(),
        hold_currency: currency_or_gold(&initiator_offer.currency),
        hold_amount: initiator_offer.amount,
        credit_currency: currency_or_gold(&counterparty_offer.currency),
        credit_amount: counterparty_offer.amount,
    })?;
    counterparty_wallet.prepare_transfer(&crate::wallet::WalletTransferInput {
        player_id: counterparty_id.into(),
        transaction_id: format!("{trade_id}:pwc"),
        transfer_id: trade_id.into(),
        hold_currency: currency_or_gold(&counterparty_offer.currency),
        hold_amount: counterparty_offer.amount,
        credit_currency: currency_or_gold(&initiator_offer.currency),
        credit_amount: initiator_offer.amount,
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn abort_in_memory(
    trade_id: &str,
    initiator: &mut Inventory,
    counterparty: &mut Inventory,
    initiator_wallet: &mut crate::wallet::Wallet,
    counterparty_wallet: &mut crate::wallet::Wallet,
    initiator_id: &str,
    counterparty_id: &str,
) {
    let _ = initiator.abort_transfer(initiator_id, &format!("{trade_id}:ai"), trade_id);
    let _ = counterparty.abort_transfer(counterparty_id, &format!("{trade_id}:ac"), trade_id);
    let _ = initiator_wallet.abort_transfer(initiator_id, &format!("{trade_id}:awi"), trade_id);
    let _ =
        counterparty_wallet.abort_transfer(counterparty_id, &format!("{trade_id}:awc"), trade_id);
}

fn validate_offer_against_inventory(
    inventory: &crate::inventory::Inventory,
    offer: &TradeOffer,
) -> Result<(), String> {
    for line in &offer.items {
        if line.instance_id.is_empty() {
            continue;
        }
        let instance = inventory
            .instance(&line.instance_id)
            .ok_or_else(|| format!("unknown instance {}", line.instance_id))?;
        if !line.item_def_id.is_empty() && instance.item_def_id != line.item_def_id {
            return Err(format!(
                "offer item_def_id {} does not match instance {}",
                line.item_def_id, instance.item_def_id
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{GrantItemInput, InstanceGrantInput, Inventory, StackLineInput};
    use crate::wallet::{Wallet, WalletAmountInput};

    fn offer_gold(amount: u64) -> TradeOfferInput {
        TradeOfferInput {
            items: vec![],
            currency: "gold".into(),
            amount,
        }
    }

    fn offer_item(item: &str, qty: u32) -> TradeOfferInput {
        TradeOfferInput {
            items: vec![TradeItemLineInput {
                item_def_id: item.into(),
                instance_id: String::new(),
                quantity: qty,
            }],
            currency: String::new(),
            amount: 0,
        }
    }

    #[test]
    fn trade_session_locks_confirms_and_cancels() {
        let mut trade = TradeSession::default();
        trade
            .propose_offer(
                "p1",
                ProposeOfferInput {
                    trade_id: "t1".into(),
                    counterparty_id: "p2".into(),
                    offer: offer_item("potion", 2),
                },
            )
            .unwrap();
        trade
            .propose_offer(
                "p2",
                ProposeOfferInput {
                    trade_id: "t1".into(),
                    counterparty_id: String::new(),
                    offer: offer_gold(10),
                },
            )
            .unwrap();
        trade
            .lock_offer(
                "p1",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
            .unwrap();
        trade
            .lock_offer(
                "p2",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
            .unwrap();
        assert_eq!(trade.state().status, TRADE_LOCKED);
        trade
            .confirm_trade(
                "p1",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
            .unwrap();
        trade
            .confirm_trade(
                "p2",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
            .unwrap();
        assert_eq!(trade.state().status, TRADE_SETTLING);
        let cancel_settling = trade.cancel_trade(
            "p1",
            TradeIdInput {
                trade_id: "t1".into(),
            },
        );
        assert!(cancel_settling.unwrap_err().contains("settling"));
        let cancel_done = {
            let mut done = trade.clone();
            done.complete_trade(
                "admin",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
            .unwrap();
            done.cancel_trade(
                "p1",
                TradeIdInput {
                    trade_id: "t1".into(),
                },
            )
        };
        assert!(cancel_done.unwrap_err().contains("completed"));

        let mut cancelled = TradeSession::default();
        cancelled
            .propose_offer(
                "p1",
                ProposeOfferInput {
                    trade_id: "t2".into(),
                    counterparty_id: "p2".into(),
                    offer: offer_gold(3),
                },
            )
            .unwrap();
        cancelled
            .cancel_trade(
                "p2",
                TradeIdInput {
                    trade_id: "t2".into(),
                },
            )
            .unwrap();
        assert_eq!(cancelled.state().status, TRADE_CANCELLED);
        cancelled
            .cancel_trade(
                "p1",
                TradeIdInput {
                    trade_id: "t2".into(),
                },
            )
            .unwrap();
    }

    #[test]
    fn settlement_swaps_items_and_gold_without_duplication() {
        let mut inv_a = Inventory::default();
        let mut inv_b = Inventory::default();
        inv_a
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: "ga".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 2,
                        stack_cap: 10,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        inv_b
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p2".into(),
                    op_id: "gb".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "rag".into(),
                        quantity: 1,
                        stack_cap: 10,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        let mut wal_a = Wallet::default();
        let mut wal_b = Wallet::default();
        wal_a
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "ma".into(),
                    currency: "gold".into(),
                    amount: 5,
                },
            )
            .unwrap();
        wal_b
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p2".into(),
                    transaction_id: "mb".into(),
                    currency: "gold".into(),
                    amount: 20,
                },
            )
            .unwrap();

        let offer_a = TradeOffer {
            items: vec![TradeItemLine {
                item_def_id: "potion".into(),
                instance_id: String::new(),
                quantity: 2,
            }],
            currency: String::new(),
            amount: 0,
        };
        let offer_b = TradeOffer {
            items: vec![],
            currency: "gold".into(),
            amount: 10,
        };
        settle_trade_in_memory(
            "t-swap", &mut inv_a, &mut inv_b, &mut wal_a, &mut wal_b, &offer_a, &offer_b,
        )
        .unwrap();
        assert_eq!(inv_a.stack_quantity("potion"), 0);
        assert_eq!(inv_b.stack_quantity("potion"), 2);
        assert_eq!(wal_a.available("gold"), 15);
        assert_eq!(wal_b.available("gold"), 10);
        assert_eq!(wal_a.held_balance("gold"), 0);
        assert_eq!(wal_b.held_balance("gold"), 0);
    }

    #[test]
    fn settlement_releases_holds_when_counterparty_cannot_pay() {
        let mut inv_a = Inventory::default();
        let mut inv_b = Inventory::default();
        inv_a
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: "ga".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 1,
                        stack_cap: 10,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        inv_b
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p2".into(),
                    op_id: "gb".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "rag".into(),
                        quantity: 1,
                        stack_cap: 10,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        let mut wal_a = Wallet::default();
        let mut wal_b = Wallet::default();
        wal_a
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "ma".into(),
                    currency: "gold".into(),
                    amount: 1,
                },
            )
            .unwrap();
        wal_b
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p2".into(),
                    transaction_id: "mb".into(),
                    currency: "gold".into(),
                    amount: 1,
                },
            )
            .unwrap();
        let offer_a = TradeOffer {
            items: vec![TradeItemLine {
                item_def_id: "potion".into(),
                instance_id: String::new(),
                quantity: 1,
            }],
            currency: String::new(),
            amount: 0,
        };
        let offer_b = TradeOffer {
            items: vec![],
            currency: "gold".into(),
            amount: 10,
        };
        let err = settle_trade_in_memory(
            "t-fail", &mut inv_a, &mut inv_b, &mut wal_a, &mut wal_b, &offer_a, &offer_b,
        )
        .unwrap_err();
        assert!(err.contains("insufficient"));
        assert_eq!(inv_a.stack_quantity("potion"), 1);
        assert_eq!(inv_a.stack_locked("potion"), 0);
        assert_eq!(wal_b.available("gold"), 1);
        assert_eq!(wal_b.held_balance("gold"), 0);
    }

    #[test]
    fn auction_bids_buyout_cancel_and_house_fee() {
        let mut listing = AuctionListing::default();
        listing
            .create_listing(
                "seller",
                CreateListingInput {
                    listing_id: "l1".into(),
                    item_def_id: "sword".into(),
                    instance_id: "sword-1".into(),
                    quantity: 1,
                    currency: "gold".into(),
                    min_bid: 10,
                    buyout: 50,
                    house_fee_bps: 500,
                    ends_at_ms: 100,
                },
            )
            .unwrap();
        listing
            .place_bid(
                "b1",
                PlaceBidInput {
                    listing_id: "l1".into(),
                    amount: 10,
                    hold_id: "h-b1".into(),
                },
                10,
            )
            .unwrap();
        listing
            .place_bid(
                "b2",
                PlaceBidInput {
                    listing_id: "l1".into(),
                    amount: 12,
                    hold_id: "h-b2".into(),
                },
                11,
            )
            .unwrap();
        assert_eq!(listing.last_outbid().unwrap().bidder_id, "b1");
        assert_eq!(listing.state().high_bidder_id, "b2");
        listing
            .buyout(
                "b3",
                BuyoutInput {
                    listing_id: "l1".into(),
                    hold_id: "h-b3".into(),
                },
                12,
            )
            .unwrap();
        assert_eq!(listing.state().status, AUCTION_SOLD);
        assert_eq!(listing.high_bid(), 50);
        assert_eq!(listing.house_fee(), 2);
        assert_eq!(listing.seller_proceeds(), 48);
        listing
            .settle_auction(
                ListingIdInput {
                    listing_id: "l1".into(),
                },
                12,
            )
            .unwrap();
        assert_eq!(listing.state().status, AUCTION_SETTLED);

        let mut cancelled = AuctionListing::default();
        cancelled
            .create_listing(
                "seller",
                CreateListingInput {
                    listing_id: "l2".into(),
                    item_def_id: "potion".into(),
                    instance_id: String::new(),
                    quantity: 1,
                    currency: "gold".into(),
                    min_bid: 5,
                    buyout: 0,
                    house_fee_bps: 0,
                    ends_at_ms: 1,
                },
            )
            .unwrap();
        cancelled
            .cancel_listing(
                "seller",
                ListingIdInput {
                    listing_id: "l2".into(),
                },
            )
            .unwrap();
        assert_eq!(cancelled.state().status, AUCTION_CANCELLED);
    }

    #[test]
    fn trade_settlement_saga_compensates_locks_and_holds() {
        let data = TradeSettlementData {
            trade_id: "t1".into(),
            initiator_id: "p1".into(),
            counterparty_id: "p2".into(),
            initiator_offer: TradeOffer {
                items: vec![TradeItemLine {
                    item_def_id: "potion".into(),
                    instance_id: String::new(),
                    quantity: 1,
                }],
                currency: String::new(),
                amount: 0,
            },
            counterparty_offer: TradeOffer {
                items: vec![],
                currency: "gold".into(),
                amount: 4,
            },
            session_version: 4,
            initiator_locked_json: String::new(),
            counterparty_locked_json: String::new(),
            committed: false,
        };
        let action = TradeSettlement::action("prepare_initiator_inventory", "t1", &data).unwrap();
        match action {
            SagaAction::Single(cmd) => {
                assert_eq!(cmd.command_type, "inventory.prepare_transfer");
                assert_eq!(cmd.destination, "Inventory:p1");
            }
            SagaAction::FanOut(_) => panic!("expected single command"),
        }
        let compensation =
            TradeSettlement::compensation("prepare_counterparty_wallet", 0, "t1", &data)
                .unwrap()
                .unwrap();
        assert_eq!(compensation.command_type, "wallet.abort_transfer");
        let finalize = TradeSettlement::compensation("finalize_initiator_outgoing", 0, "t1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(finalize.command_type, "inventory.finalize_outgoing");
        let mut committed = data.clone();
        committed.committed = true;
        let recover =
            TradeSettlement::compensation("commit_initiator_inventory", 0, "t1", &committed)
                .unwrap()
                .unwrap();
        assert_eq!(recover.command_type, "inventory.commit_transfer");
        let recover_input: crate::inventory::InventoryTransferInput =
            serde_json::from_slice(&recover.payload).unwrap();
        assert_eq!(recover_input.op_id, "t1:cii");
        let abort_after_commit =
            TradeSettlement::compensation("prepare_counterparty_wallet", 0, "t1", &committed)
                .unwrap()
                .unwrap();
        assert_eq!(abort_after_commit.command_type, "wallet.recover_transfer");
        assert_eq!(TradeSettlement::steps().len(), 20);
    }

    #[test]
    fn unique_trade_preserves_instance_metadata_and_rejects_mismatched_defs() {
        let mut inv_a = Inventory::default();
        let mut inv_b = Inventory::default();
        inv_a
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: "g-sword".into(),
                    stacks: vec![],
                    instances: vec![InstanceGrantInput {
                        instance_id: "sword-1".into(),
                        item_def_id: "sword".into(),
                        durability: 37,
                        attributes_json: "{\"plus\":2}".into(),
                        soulbound: false,
                    }],
                },
            )
            .unwrap();
        inv_b
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p2".into(),
                    op_id: "g-rag".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "rag".into(),
                        quantity: 1,
                        stack_cap: 10,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        let mut wal_a = Wallet::default();
        let mut wal_b = Wallet::default();
        wal_a
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "ma".into(),
                    currency: "gold".into(),
                    amount: 1,
                },
            )
            .unwrap();
        wal_b
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p2".into(),
                    transaction_id: "mb".into(),
                    currency: "gold".into(),
                    amount: 1,
                },
            )
            .unwrap();

        let mismatched = TradeOffer {
            items: vec![TradeItemLine {
                item_def_id: "legendary".into(),
                instance_id: "sword-1".into(),
                quantity: 1,
            }],
            currency: String::new(),
            amount: 0,
        };
        let empty = TradeOffer {
            items: vec![],
            currency: "gold".into(),
            amount: 0,
        };
        let mismatch = settle_trade_in_memory(
            "t-mismatch",
            &mut inv_a,
            &mut inv_b,
            &mut wal_a,
            &mut wal_b,
            &mismatched,
            &empty,
        );
        assert!(mismatch.unwrap_err().contains("does not match"));
        assert_eq!(inv_a.instance("sword-1").unwrap().durability, 37);

        let honest = TradeOffer {
            items: vec![TradeItemLine {
                item_def_id: "sword".into(),
                instance_id: "sword-1".into(),
                quantity: 1,
            }],
            currency: String::new(),
            amount: 0,
        };
        settle_trade_in_memory(
            "t-unique", &mut inv_a, &mut inv_b, &mut wal_a, &mut wal_b, &honest, &empty,
        )
        .unwrap();
        let received = inv_b.instance("sword-1").unwrap();
        assert_eq!(received.item_def_id, "sword");
        assert_eq!(received.durability, 37);
        assert_eq!(received.attributes_json, "{\"plus\":2}");
        assert!(inv_a.instance("sword-1").is_none());
    }

    #[test]
    fn auction_deadline_blocks_late_bids_and_early_settlement() {
        let mut listing = AuctionListing::default();
        listing
            .create_listing(
                "seller",
                CreateListingInput {
                    listing_id: "l-deadline".into(),
                    item_def_id: "sword".into(),
                    instance_id: String::new(),
                    quantity: 1,
                    currency: "gold".into(),
                    min_bid: 10,
                    buyout: 40,
                    house_fee_bps: 0,
                    ends_at_ms: 50,
                },
            )
            .unwrap();
        listing
            .place_bid(
                "b1",
                PlaceBidInput {
                    listing_id: "l-deadline".into(),
                    amount: 10,
                    hold_id: "h1".into(),
                },
                20,
            )
            .unwrap();
        let early_settle = listing.settle_auction(
            ListingIdInput {
                listing_id: "l-deadline".into(),
            },
            20,
        );
        assert!(early_settle.unwrap_err().contains("has not ended"));
        let late_bid = listing.place_bid(
            "b2",
            PlaceBidInput {
                listing_id: "l-deadline".into(),
                amount: 12,
                hold_id: "h2".into(),
            },
            50,
        );
        assert!(late_bid.unwrap_err().contains("has ended"));
        let late_buyout = listing.buyout(
            "b3",
            BuyoutInput {
                listing_id: "l-deadline".into(),
                hold_id: "h3".into(),
            },
            51,
        );
        assert!(late_buyout.unwrap_err().contains("has ended"));
        listing
            .settle_auction(
                ListingIdInput {
                    listing_id: "l-deadline".into(),
                },
                50,
            )
            .unwrap();
        assert_eq!(listing.state().status, AUCTION_SETTLED);
        assert_eq!(listing.high_bidder_id(), "b1");
    }
}
