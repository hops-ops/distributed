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
    mount_auction_listing, AuctionBid, AuctionListing, AuctionListingState, BuyoutInput,
    CreateListingInput, ListingIdInput, PlaceBidInput, AUCTION_ACTIVE, AUCTION_CANCELLED,
    AUCTION_LISTING, AUCTION_SETTLED, AUCTION_SOLD, BUYOUT, CANCEL_LISTING, CREATE_LISTING,
    PLACE_BID, SETTLE_AUCTION,
};
pub use session::{
    mount_trade_session, ProposeOfferInput, TradeIdInput, TradeItemLine, TradeItemLineInput,
    TradeOffer, TradeOfferInput, TradeSession, TradeSessionState, CANCEL_TRADE, CONFIRM_TRADE,
    LOCK_OFFER, PROPOSE_OFFER, TRADE_CANCELLED, TRADE_COMPLETED, TRADE_LOCKED, TRADE_OPEN,
    TRADE_SESSION, TRADE_SETTLING,
};

use std::time::Duration;

use crate::inventory::{
    DeliverLockedInput, GrantItemInput, InstanceGrantInput, LockItemInput, StackLineInput,
    UnlockItemInput,
};
use crate::wallet::{WalletAmountInput, WalletHoldInput, WalletHoldRefInput};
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
}

/// Cross-cell trade settlement: lock both inventories, hold both wallets,
/// deliver locked items, grant received items, capture holds, credit the
/// other side. Compensation unlocks and releases.
pub struct TradeSettlement;

const STEP_TIMEOUT: Duration = Duration::from_secs(15);

impl SagaDefinition for TradeSettlement {
    const SAGA_TYPE: &'static str = "game.trade_settlement";
    const REPLY_TO: &'static str = "trade-settlement";
    const TIMEOUT_COMMAND: &'static str = "trade.settlement.timeout";
    type Data = TradeSettlementData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[
            SagaStep::new("lock_initiator_items", STEP_TIMEOUT),
            SagaStep::new("lock_counterparty_items", STEP_TIMEOUT),
            SagaStep::new("hold_initiator_funds", STEP_TIMEOUT),
            SagaStep::new("hold_counterparty_funds", STEP_TIMEOUT),
            SagaStep::new("deliver_initiator_items", STEP_TIMEOUT),
            SagaStep::new("receive_counterparty_items", STEP_TIMEOUT),
            SagaStep::new("deliver_counterparty_items", STEP_TIMEOUT),
            SagaStep::new("receive_initiator_items", STEP_TIMEOUT),
            SagaStep::new("capture_initiator_hold", STEP_TIMEOUT),
            SagaStep::new("credit_counterparty", STEP_TIMEOUT),
            SagaStep::new("capture_counterparty_hold", STEP_TIMEOUT),
            SagaStep::new("credit_initiator", STEP_TIMEOUT),
        ];
        STEPS
    }

    fn action(step: &str, saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        let lock_i = format!("{saga_id}:i");
        let lock_c = format!("{saga_id}:c");
        match step {
            "lock_initiator_items" => json_cmd(
                inventory_dest(&data.initiator_id),
                "inventory.lock",
                &lock_input(&data.initiator_id, saga_id, &lock_i, &data.initiator_offer),
            ),
            "lock_counterparty_items" => json_cmd(
                inventory_dest(&data.counterparty_id),
                "inventory.lock",
                &lock_input(
                    &data.counterparty_id,
                    &format!("{saga_id}:lock-c"),
                    &lock_c,
                    &data.counterparty_offer,
                ),
            ),
            "hold_initiator_funds" => json_cmd(
                wallet_dest(&data.initiator_id),
                "wallet.hold",
                &hold_input(&data.initiator_id, saga_id, &lock_i, &data.initiator_offer),
            ),
            "hold_counterparty_funds" => json_cmd(
                wallet_dest(&data.counterparty_id),
                "wallet.hold",
                &hold_input(
                    &data.counterparty_id,
                    &format!("{saga_id}:hold-c"),
                    &lock_c,
                    &data.counterparty_offer,
                ),
            ),
            "deliver_initiator_items" => json_cmd(
                inventory_dest(&data.initiator_id),
                "inventory.deliver_locked",
                &DeliverLockedInput {
                    player_id: data.initiator_id.clone(),
                    op_id: format!("{saga_id}:del-i"),
                    lock_id: lock_i,
                },
            ),
            "receive_counterparty_items" => json_cmd(
                inventory_dest(&data.counterparty_id),
                "inventory.grant",
                &grant_from_offer(
                    &data.counterparty_id,
                    &format!("{saga_id}:rcv-c"),
                    &data.initiator_offer,
                ),
            ),
            "deliver_counterparty_items" => json_cmd(
                inventory_dest(&data.counterparty_id),
                "inventory.deliver_locked",
                &DeliverLockedInput {
                    player_id: data.counterparty_id.clone(),
                    op_id: format!("{saga_id}:del-c"),
                    lock_id: lock_c,
                },
            ),
            "receive_initiator_items" => json_cmd(
                inventory_dest(&data.initiator_id),
                "inventory.grant",
                &grant_from_offer(
                    &data.initiator_id,
                    &format!("{saga_id}:rcv-i"),
                    &data.counterparty_offer,
                ),
            ),
            "capture_initiator_hold" => json_cmd(
                wallet_dest(&data.initiator_id),
                "wallet.capture_hold",
                &WalletHoldRefInput {
                    player_id: data.initiator_id.clone(),
                    transaction_id: format!("{saga_id}:cap-i"),
                    hold_id: lock_i,
                },
            ),
            "credit_counterparty" => json_cmd(
                wallet_dest(&data.counterparty_id),
                "wallet.credit",
                &credit_input(
                    &data.counterparty_id,
                    &format!("{saga_id}:pay-c"),
                    &data.initiator_offer,
                ),
            ),
            "capture_counterparty_hold" => json_cmd(
                wallet_dest(&data.counterparty_id),
                "wallet.capture_hold",
                &WalletHoldRefInput {
                    player_id: data.counterparty_id.clone(),
                    transaction_id: format!("{saga_id}:cap-c"),
                    hold_id: lock_c,
                },
            ),
            "credit_initiator" => json_cmd(
                wallet_dest(&data.initiator_id),
                "wallet.credit",
                &credit_input(
                    &data.initiator_id,
                    &format!("{saga_id}:pay-i"),
                    &data.counterparty_offer,
                ),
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
        let lock_i = format!("{saga_id}:i");
        let lock_c = format!("{saga_id}:c");
        let command = match step {
            "lock_initiator_items" => Some(SagaCommand::json(
                inventory_dest(&data.initiator_id),
                "inventory.unlock",
                &UnlockItemInput {
                    player_id: data.initiator_id.clone(),
                    op_id: format!("{saga_id}:un-i"),
                    lock_id: lock_i,
                },
            )?),
            "lock_counterparty_items" => Some(SagaCommand::json(
                inventory_dest(&data.counterparty_id),
                "inventory.unlock",
                &UnlockItemInput {
                    player_id: data.counterparty_id.clone(),
                    op_id: format!("{saga_id}:un-c"),
                    lock_id: lock_c,
                },
            )?),
            "hold_initiator_funds" => Some(SagaCommand::json(
                wallet_dest(&data.initiator_id),
                "wallet.release_hold",
                &WalletHoldRefInput {
                    player_id: data.initiator_id.clone(),
                    transaction_id: format!("{saga_id}:rel-i"),
                    hold_id: lock_i,
                },
            )?),
            "hold_counterparty_funds" => Some(SagaCommand::json(
                wallet_dest(&data.counterparty_id),
                "wallet.release_hold",
                &WalletHoldRefInput {
                    player_id: data.counterparty_id.clone(),
                    transaction_id: format!("{saga_id}:rel-c"),
                    hold_id: lock_c,
                },
            )?),
            // Delivery / capture / credit are the point of no return for that
            // asset; earlier steps compensate. A failed grant after deliver is
            // retried by the saga runner rather than inventing items.
            _ => None,
        };
        Ok(command)
    }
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

fn hold_input(player_id: &str, tx: &str, hold_id: &str, offer: &TradeOffer) -> WalletHoldInput {
    WalletHoldInput {
        player_id: player_id.into(),
        transaction_id: tx.into(),
        hold_id: hold_id.into(),
        currency: if offer.currency.is_empty() {
            "gold".into()
        } else {
            offer.currency.clone()
        },
        amount: offer.amount,
    }
}

fn grant_from_offer(player_id: &str, op_id: &str, offer: &TradeOffer) -> GrantItemInput {
    let mut stacks = Vec::new();
    let mut instances = Vec::new();
    for line in &offer.items {
        if line.instance_id.is_empty() {
            stacks.push(StackLineInput {
                item_def_id: line.item_def_id.clone(),
                quantity: line.quantity,
                stack_cap: 999,
            });
        } else {
            instances.push(InstanceGrantInput {
                instance_id: line.instance_id.clone(),
                item_def_id: if line.item_def_id.is_empty() {
                    "item".into()
                } else {
                    line.item_def_id.clone()
                },
                durability: 1,
                attributes_json: "{}".into(),
                soulbound: false,
            });
        }
    }
    GrantItemInput {
        player_id: player_id.into(),
        op_id: op_id.into(),
        stacks,
        instances,
    }
}

fn credit_input(player_id: &str, tx: &str, offer: &TradeOffer) -> WalletAmountInput {
    WalletAmountInput {
        player_id: player_id.into(),
        transaction_id: tx.into(),
        currency: if offer.currency.is_empty() {
            "gold".into()
        } else {
            offer.currency.clone()
        },
        amount: offer.amount,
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

    lock_offer_now(initiator, &initiator_id, trade_id, &lock_i, initiator_offer)?;
    let lock_cp = lock_offer_now(
        counterparty,
        &counterparty_id,
        &format!("{trade_id}:lc"),
        &lock_c,
        counterparty_offer,
    );
    if let Err(err) = lock_cp {
        let _ = initiator.unlock(
            &initiator_id,
            UnlockItemInput {
                player_id: initiator_id.clone(),
                op_id: format!("{trade_id}:ui"),
                lock_id: lock_i,
            },
        );
        return Err(err);
    }
    if let Err(err) = hold_offer_now(
        initiator_wallet,
        &initiator_id,
        trade_id,
        &lock_i,
        initiator_offer,
    ) {
        release_both(
            initiator,
            counterparty,
            initiator_wallet,
            counterparty_wallet,
            &initiator_id,
            &counterparty_id,
            trade_id,
            &lock_i,
            &lock_c,
        );
        return Err(err);
    }
    if let Err(err) = hold_offer_now(
        counterparty_wallet,
        &counterparty_id,
        &format!("{trade_id}:hc"),
        &lock_c,
        counterparty_offer,
    ) {
        release_both(
            initiator,
            counterparty,
            initiator_wallet,
            counterparty_wallet,
            &initiator_id,
            &counterparty_id,
            trade_id,
            &lock_i,
            &lock_c,
        );
        return Err(err);
    }

    deliver_and_grant(
        initiator,
        counterparty,
        &initiator_id,
        &counterparty_id,
        trade_id,
        &lock_i,
        initiator_offer,
        "i",
    )?;
    deliver_and_grant(
        counterparty,
        initiator,
        &counterparty_id,
        &initiator_id,
        trade_id,
        &lock_c,
        counterparty_offer,
        "c",
    )?;
    capture_and_credit(
        initiator_wallet,
        counterparty_wallet,
        &initiator_id,
        &counterparty_id,
        trade_id,
        &lock_i,
        initiator_offer,
        "i",
    )?;
    capture_and_credit(
        counterparty_wallet,
        initiator_wallet,
        &counterparty_id,
        &initiator_id,
        trade_id,
        &lock_c,
        counterparty_offer,
        "c",
    )?;
    Ok(())
}

fn lock_offer_now(
    inventory: &mut crate::inventory::Inventory,
    player_id: &str,
    op_id: &str,
    lock_id: &str,
    offer: &TradeOffer,
) -> Result<(), String> {
    if offer.items.is_empty() {
        return Ok(());
    }
    inventory
        .lock(player_id, lock_input(player_id, op_id, lock_id, offer))
        .map(|_| ())
}

fn hold_offer_now(
    wallet: &mut crate::wallet::Wallet,
    player_id: &str,
    tx: &str,
    hold_id: &str,
    offer: &TradeOffer,
) -> Result<(), String> {
    if offer.amount == 0 {
        return Ok(());
    }
    wallet
        .hold(player_id, hold_input(player_id, tx, hold_id, offer))
        .map(|_| ())
}

#[allow(clippy::too_many_arguments)]
fn release_both(
    initiator: &mut crate::inventory::Inventory,
    counterparty: &mut crate::inventory::Inventory,
    initiator_wallet: &mut crate::wallet::Wallet,
    counterparty_wallet: &mut crate::wallet::Wallet,
    initiator_id: &str,
    counterparty_id: &str,
    trade_id: &str,
    lock_i: &str,
    lock_c: &str,
) {
    let _ = initiator.unlock(
        initiator_id,
        UnlockItemInput {
            player_id: initiator_id.into(),
            op_id: format!("{trade_id}:rel-i"),
            lock_id: lock_i.into(),
        },
    );
    let _ = counterparty.unlock(
        counterparty_id,
        UnlockItemInput {
            player_id: counterparty_id.into(),
            op_id: format!("{trade_id}:rel-c"),
            lock_id: lock_c.into(),
        },
    );
    let _ = initiator_wallet.release_hold(
        initiator_id,
        WalletHoldRefInput {
            player_id: initiator_id.into(),
            transaction_id: format!("{trade_id}:wr-i"),
            hold_id: lock_i.into(),
        },
    );
    let _ = counterparty_wallet.release_hold(
        counterparty_id,
        WalletHoldRefInput {
            player_id: counterparty_id.into(),
            transaction_id: format!("{trade_id}:wr-c"),
            hold_id: lock_c.into(),
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn deliver_and_grant(
    from: &mut crate::inventory::Inventory,
    to: &mut crate::inventory::Inventory,
    from_id: &str,
    to_id: &str,
    trade_id: &str,
    lock_id: &str,
    offer: &TradeOffer,
    side: &str,
) -> Result<(), String> {
    if offer.items.is_empty() {
        return Ok(());
    }
    from.deliver_locked(
        "admin",
        DeliverLockedInput {
            player_id: from_id.into(),
            op_id: format!("{trade_id}:d{side}"),
            lock_id: lock_id.into(),
        },
    )?;
    to.grant(
        "admin",
        grant_from_offer(to_id, &format!("{trade_id}:g{side}"), offer),
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn capture_and_credit(
    from: &mut crate::wallet::Wallet,
    to: &mut crate::wallet::Wallet,
    from_id: &str,
    to_id: &str,
    trade_id: &str,
    hold_id: &str,
    offer: &TradeOffer,
    side: &str,
) -> Result<(), String> {
    if offer.amount == 0 {
        return Ok(());
    }
    from.capture_hold(
        "admin",
        WalletHoldRefInput {
            player_id: from_id.into(),
            transaction_id: format!("{trade_id}:c{side}"),
            hold_id: hold_id.into(),
        },
    )?;
    to.credit(
        "admin",
        WalletAmountInput {
            player_id: to_id.into(),
            transaction_id: format!("{trade_id}:p{side}"),
            currency: offer.currency.clone(),
            amount: offer.amount,
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{GrantItemInput, Inventory, StackLineInput};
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
                    ends_at_ms: 9,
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
            )
            .unwrap();
        assert_eq!(listing.state().status, AUCTION_SOLD);
        assert_eq!(listing.high_bid(), 50);
        assert_eq!(listing.house_fee(), 2);
        assert_eq!(listing.seller_proceeds(), 48);
        listing
            .settle_auction(
                "admin",
                ListingIdInput {
                    listing_id: "l1".into(),
                },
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
        };
        let action = TradeSettlement::action("lock_initiator_items", "t1", &data).unwrap();
        match action {
            SagaAction::Single(cmd) => {
                assert_eq!(cmd.command_type, "inventory.lock");
                assert_eq!(cmd.destination, "Inventory:p1");
            }
            SagaAction::FanOut(_) => panic!("expected single command"),
        }
        let compensation = TradeSettlement::compensation("hold_counterparty_funds", 0, "t1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(compensation.command_type, "wallet.release_hold");
        assert_eq!(TradeSettlement::steps().len(), 12);
    }
}
