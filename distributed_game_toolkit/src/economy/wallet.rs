//! Per-player multi-currency wallet with available and held (escrow) balances.
//!
//! One [`Wallet`] per principal (`Wallet:{player_id}`). Every movement is
//! keyed by `transaction_id` and recorded as a double-entry ledger line so
//! retries never duplicate a credit or debit. Holds move value from
//! `available` to `held` for trades and auctions.

#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};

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

use crate::error::{require_amount, require_currency, require_id, require_op_id, CURRENCIES_MAX};

/// Aggregate type (cell `Wallet:{player_id}`).
pub const WALLET: &str = "Wallet";
/// Credit available balance.
pub const CREDIT: &str = Credit::COMMAND;
/// Debit available balance.
pub const DEBIT: &str = Debit::COMMAND;
/// Move available → held.
pub const HOLD: &str = Hold::COMMAND;
/// Consume a hold (value leaves the wallet).
pub const CAPTURE_HOLD: &str = CaptureHold::COMMAND;
/// Return a hold to available.
pub const RELEASE_HOLD: &str = ReleaseHold::COMMAND;

/// Ledger account: player available.
pub const ACCOUNT_AVAILABLE: &str = "available";
/// Ledger account: player held.
pub const ACCOUNT_HELD: &str = "held";
/// Ledger account: issuance / sink outside the player.
pub const ACCOUNT_EXTERNAL: &str = "external";

/// Balances for one currency.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyBalance {
    /// Spendable balance.
    pub available: u64,
    /// Escrowed balance.
    pub held: u64,
}

/// One double-entry ledger line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    /// Transaction id.
    pub transaction_id: String,
    /// Currency.
    pub currency: String,
    /// Debit account.
    pub debit_account: String,
    /// Credit account.
    pub credit_account: String,
    /// Amount.
    pub amount: u64,
}

/// One outstanding hold.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletHold {
    /// Hold id.
    pub hold_id: String,
    /// Currency.
    pub currency: String,
    /// Amount held.
    pub amount: u64,
}

/// One player's wallet.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Wallet {
    entity: Entity,
    player_id: String,
    balances: BTreeMap<String, CurrencyBalance>,
    holds: BTreeMap<String, WalletHold>,
    tombstones: BTreeSet<String>,
    applied: BTreeSet<String>,
    ledger: Vec<LedgerEntry>,
    transfers: BTreeMap<String, WalletTransfer>,
}

/// Wallet side of a settlement transfer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletTransfer {
    /// Transfer id.
    pub transfer_id: String,
    /// `prepared`, `committed`, or `aborted`.
    pub phase: String,
    /// Hold id for outgoing funds.
    pub hold_id: String,
    /// Currency held.
    pub currency: String,
    /// Amount held.
    pub hold_amount: u64,
    /// Amount this wallet will receive.
    pub credit_amount: u64,
    /// Currency to credit.
    pub credit_currency: String,
    /// Hold captured.
    pub captured: bool,
    /// Credit applied.
    pub credited: bool,
}

/// Post-transition wallet: one `wallets` read-model row.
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
pub struct WalletState {
    /// Principal.
    pub player_id: String,
    /// Balances as JSON (`currency` → `{available, held}`).
    pub balances_json: String,
    /// Outstanding holds as JSON.
    pub holds_json: String,
    /// Ledger length.
    pub ledger_len: u32,
}

impl From<&Wallet> for WalletState {
    fn from(wallet: &Wallet) -> Self {
        Self {
            player_id: wallet.player_id.clone(),
            balances_json: serde_json::to_string(&wallet.balances).unwrap_or_else(|_| "{}".into()),
            holds_json: serde_json::to_string(&wallet.holds).unwrap_or_else(|_| "{}".into()),
            ledger_len: wallet.ledger.len() as u32,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "Wallet",
    events = "WalletEvent",
    domain_state = WalletState
)]
impl Wallet {
    /// Credit available balance. Duplicate `transaction_id` is a no-op.
    #[command(
        "wallet.credit",
        shard = player_id,
        load = or_create,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn credit(
        &mut self,
        #[principal] _admin: &str,
        input: WalletAmountInput,
    ) -> Result<WalletState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.bind_player(&player_id)?;
        let transaction_id = require_op_id("transaction_id", &input.transaction_id)?;
        let currency = require_currency(&input.currency)?;
        if self.applied.contains(&transaction_id) {
            return Ok(self.state());
        }
        if input.amount == 0 {
            self.credited(player_id, transaction_id, currency, 0)
                .map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        let amount = require_amount(input.amount)?;
        if !self.balances.contains_key(&currency) && self.balances.len() >= CURRENCIES_MAX {
            return Err(format!("at most {CURRENCIES_MAX} currencies"));
        }
        self.credited(player_id, transaction_id, currency, amount)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Debit available balance. Overdrafts are rejected. Duplicate
    /// `transaction_id` is a no-op.
    #[command(
        "wallet.debit",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn debit(
        &mut self,
        #[principal] principal: &str,
        input: WalletAmountInput,
    ) -> Result<WalletState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_wallet(&player_id)?;
        self.require_actor(principal, &player_id)?;
        let transaction_id = require_op_id("transaction_id", &input.transaction_id)?;
        let currency = require_currency(&input.currency)?;
        let amount = require_amount(input.amount)?;
        if self.applied.contains(&transaction_id) {
            return Ok(self.state());
        }
        if self.available(&currency) < amount {
            return Err("insufficient funds".into());
        }
        self.debited(transaction_id, currency, amount)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Hold available funds. Duplicate `transaction_id` is a no-op. A
    /// tombstoned hold id is rejected.
    #[command(
        "wallet.hold",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn hold(
        &mut self,
        #[principal] principal: &str,
        input: WalletHoldInput,
    ) -> Result<WalletState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_wallet(&player_id)?;
        self.require_actor(principal, &player_id)?;
        let transaction_id = require_op_id("transaction_id", &input.transaction_id)?;
        let hold_id = require_op_id("hold_id", &input.hold_id)?;
        let currency = require_currency(&input.currency)?;
        if self.applied.contains(&transaction_id) {
            return Ok(self.state());
        }
        if self.tombstones.contains(&hold_id) {
            return Err("hold was released".into());
        }
        if input.amount == 0 {
            self.tx_recorded(transaction_id)
                .map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        let amount = require_amount(input.amount)?;
        if let Some(existing) = self.holds.get(&hold_id) {
            if existing.currency == currency && existing.amount == amount {
                self.tx_recorded(transaction_id)
                    .map_err(|e| e.to_string())?;
                return Ok(self.state());
            }
            return Err("hold_id already held with a different amount".into());
        }
        if self.available(&currency) < amount {
            return Err("insufficient funds".into());
        }
        self.held(transaction_id, hold_id, currency, amount)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Capture a hold: held value leaves the wallet.
    #[command(
        "wallet.capture_hold",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn capture_hold(
        &mut self,
        #[principal] _admin: &str,
        input: WalletHoldRefInput,
    ) -> Result<WalletState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_wallet(&player_id)?;
        let transaction_id = require_op_id("transaction_id", &input.transaction_id)?;
        let hold_id = require_op_id("hold_id", &input.hold_id)?;
        if self.applied.contains(&transaction_id) {
            return Ok(self.state());
        }
        let Some(hold) = self.holds.get(&hold_id).cloned() else {
            self.tx_recorded(transaction_id)
                .map_err(|e| e.to_string())?;
            return Ok(self.state());
        };
        self.hold_captured(transaction_id, hold)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Release a hold back to available. Missing hold records a tombstone.
    #[command(
        "wallet.release_hold",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn release_hold(
        &mut self,
        #[principal] principal: &str,
        input: WalletHoldRefInput,
    ) -> Result<WalletState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.bind_player(&player_id)?;
        self.require_actor(principal, &player_id)?;
        let transaction_id = require_op_id("transaction_id", &input.transaction_id)?;
        let hold_id = require_op_id("hold_id", &input.hold_id)?;
        if self.applied.contains(&transaction_id) {
            return Ok(self.state());
        }
        if let Some(hold) = self.holds.get(&hold_id).cloned() {
            self.hold_released(transaction_id, hold)
                .map_err(|e| e.to_string())?;
        } else {
            self.hold_tombstoned(player_id, transaction_id, hold_id)
                .map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    #[event("wallet.credited", version = 1, domain)]
    fn credited(
        &mut self,
        player_id: String,
        transaction_id: String,
        currency: String,
        amount: u64,
    ) {
        self.open(&player_id);
        let balance = self.balances.entry(currency.clone()).or_default();
        balance.available += amount;
        self.record(
            transaction_id,
            currency,
            ACCOUNT_EXTERNAL,
            ACCOUNT_AVAILABLE,
            amount,
        );
    }

    #[event("wallet.debited", version = 1, domain)]
    fn debited(&mut self, transaction_id: String, currency: String, amount: u64) {
        if let Some(balance) = self.balances.get_mut(&currency) {
            balance.available = balance.available.saturating_sub(amount);
        }
        self.record(
            transaction_id,
            currency,
            ACCOUNT_AVAILABLE,
            ACCOUNT_EXTERNAL,
            amount,
        );
    }

    #[event("wallet.held", version = 1, domain)]
    fn held(&mut self, transaction_id: String, hold_id: String, currency: String, amount: u64) {
        let balance = self.balances.entry(currency.clone()).or_default();
        balance.available = balance.available.saturating_sub(amount);
        balance.held += amount;
        self.holds.insert(
            hold_id.clone(),
            WalletHold {
                hold_id,
                currency: currency.clone(),
                amount,
            },
        );
        self.record(
            transaction_id,
            currency,
            ACCOUNT_AVAILABLE,
            ACCOUNT_HELD,
            amount,
        );
    }

    #[event("wallet.hold_captured", version = 1, domain)]
    fn hold_captured(&mut self, transaction_id: String, hold: WalletHold) {
        if let Some(balance) = self.balances.get_mut(&hold.currency) {
            balance.held = balance.held.saturating_sub(hold.amount);
        }
        self.holds.remove(&hold.hold_id);
        self.tombstones.insert(hold.hold_id);
        self.record(
            transaction_id,
            hold.currency,
            ACCOUNT_HELD,
            ACCOUNT_EXTERNAL,
            hold.amount,
        );
    }

    #[event("wallet.hold_released", version = 1, domain)]
    fn hold_released(&mut self, transaction_id: String, hold: WalletHold) {
        if let Some(balance) = self.balances.get_mut(&hold.currency) {
            balance.held = balance.held.saturating_sub(hold.amount);
            balance.available += hold.amount;
        }
        self.holds.remove(&hold.hold_id);
        self.tombstones.insert(hold.hold_id);
        self.record(
            transaction_id,
            hold.currency,
            ACCOUNT_HELD,
            ACCOUNT_AVAILABLE,
            hold.amount,
        );
    }

    #[event("wallet.hold_tombstoned", version = 1, domain)]
    fn hold_tombstoned(&mut self, player_id: String, transaction_id: String, hold_id: String) {
        self.open(&player_id);
        self.tombstones.insert(hold_id);
        self.applied.insert(transaction_id);
    }

    #[event("wallet.tx_recorded", version = 1, domain)]
    fn tx_recorded(&mut self, transaction_id: String) {
        self.applied.insert(transaction_id);
    }

    #[event("wallet.transfer_prepared", version = 1, domain)]
    fn transfer_prepared(&mut self, transaction_id: String, transfer: WalletTransfer) {
        self.transfers
            .insert(transfer.transfer_id.clone(), transfer);
        self.applied.insert(transaction_id);
    }

    #[event("wallet.transfer_committed", version = 1, domain)]
    fn transfer_committed(&mut self, transaction_id: String, transfer_id: String) {
        if let Some(transfer) = self.transfers.get_mut(&transfer_id) {
            transfer.phase = "committed".into();
        }
        self.applied.insert(transaction_id);
    }

    #[event("wallet.transfer_aborted", version = 1, domain)]
    fn transfer_aborted(&mut self, player_id: String, transaction_id: String, transfer_id: String) {
        self.open(&player_id);
        self.transfers.insert(
            transfer_id.clone(),
            WalletTransfer {
                transfer_id,
                phase: "aborted".into(),
                ..WalletTransfer::default()
            },
        );
        self.applied.insert(transaction_id);
    }

    #[event("wallet.transfer_captured", version = 1, domain)]
    fn transfer_captured(&mut self, transaction_id: String, transfer_id: String) {
        if let Some(transfer) = self.transfers.get_mut(&transfer_id) {
            transfer.captured = true;
        }
        self.applied.insert(transaction_id);
    }

    #[event("wallet.transfer_credited", version = 1, domain)]
    fn transfer_credited(&mut self, transaction_id: String, transfer_id: String) {
        if let Some(transfer) = self.transfers.get_mut(&transfer_id) {
            transfer.credited = true;
        }
        self.applied.insert(transaction_id);
    }
}

impl Wallet {
    /// Outward state.
    pub fn state(&self) -> WalletState {
        WalletState::from(self)
    }

    /// Available balance.
    pub fn available(&self, currency: &str) -> u64 {
        self.balances
            .get(currency)
            .map(|balance| balance.available)
            .unwrap_or(0)
    }

    /// Held balance.
    pub fn held_balance(&self, currency: &str) -> u64 {
        self.balances
            .get(currency)
            .map(|balance| balance.held)
            .unwrap_or(0)
    }

    /// Ledger entries.
    pub fn ledger(&self) -> &[LedgerEntry] {
        &self.ledger
    }

    /// Outstanding hold.
    pub fn hold_record(&self, hold_id: &str) -> Option<&WalletHold> {
        self.holds.get(hold_id)
    }

    fn open(&mut self, player_id: &str) {
        if self.player_id.is_empty() {
            self.entity.set_id(player_id);
            self.player_id = player_id.to_string();
        }
    }

    fn bind_player(&self, player_id: &str) -> Result<(), String> {
        if self.player_id.is_empty() || self.player_id == player_id {
            Ok(())
        } else {
            Err("wallet belongs to another player".into())
        }
    }

    fn require_wallet(&self, player_id: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("wallet is not open".into())
        } else if self.player_id != player_id {
            Err("wallet belongs to another player".into())
        } else {
            Ok(())
        }
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("wallet is not open".into())
        } else if self.player_id != principal {
            Err("not your wallet".into())
        } else {
            Ok(())
        }
    }

    fn require_actor(&self, actor: &str, player_id: &str) -> Result<(), String> {
        if actor == player_id {
            Ok(())
        } else {
            Err("not your wallet".into())
        }
    }

    /// Outstanding transfer, if recorded.
    pub fn transfer(&self, transfer_id: &str) -> Option<&WalletTransfer> {
        self.transfers.get(transfer_id)
    }

    /// Reserve outgoing funds and incoming credit capacity.
    pub fn prepare_transfer(&mut self, input: &WalletTransferInput) -> Result<(), String> {
        let player_id = input.player_id.as_str();
        let transaction_id = input.transaction_id.as_str();
        let transfer_id = input.transfer_id.as_str();
        let hold_currency = input.hold_currency.as_str();
        let hold_amount = input.hold_amount;
        let credit_currency = input.credit_currency.as_str();
        let credit_amount = input.credit_amount;
        let player_id = require_id("player_id", player_id)?;
        self.bind_player(&player_id)?;
        if self.player_id.is_empty() {
            return Err("wallet is not open".into());
        }
        self.require_wallet(&player_id)?;
        let transaction_id = require_op_id("transaction_id", transaction_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        if let Some(existing) = self.transfers.get(&transfer_id) {
            if existing.phase == "aborted" {
                return Err("transfer was cancelled".into());
            }
            return Ok(());
        }
        if credit_amount > 0 {
            let currency = require_currency(credit_currency)?;
            if !self.balances.contains_key(&currency) && self.balances.len() >= CURRENCIES_MAX {
                return Err(format!("at most {CURRENCIES_MAX} currencies"));
            }
        }
        if hold_amount > 0 {
            self.hold(
                &player_id,
                WalletHoldInput {
                    player_id: player_id.clone(),
                    transaction_id: transaction_id.clone(),
                    hold_id: transfer_id.clone(),
                    currency: hold_currency.into(),
                    amount: hold_amount,
                },
            )?;
        }
        self.transfer_prepared(
            transaction_id,
            WalletTransfer {
                transfer_id: transfer_id.clone(),
                phase: "prepared".into(),
                hold_id: if hold_amount == 0 {
                    String::new()
                } else {
                    transfer_id
                },
                currency: hold_currency.into(),
                hold_amount,
                credit_amount,
                credit_currency: credit_currency.into(),
                captured: hold_amount == 0,
                credited: credit_amount == 0,
            },
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Record the durable commit. Abort after this does not release funds.
    pub fn commit_transfer(
        &mut self,
        player_id: &str,
        transaction_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        self.require_wallet(&require_id("player_id", player_id)?)?;
        let transaction_id = require_op_id("transaction_id", transaction_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        let transfer = self
            .transfers
            .get(&transfer_id)
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase == "aborted" {
            return Err("transfer was cancelled".into());
        }
        if transfer.phase == "committed" || self.applied.contains(&transaction_id) {
            return Ok(());
        }
        self.transfer_committed(transaction_id, transfer_id)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Abort a prepared wallet transfer. Committed transfers stay held.
    pub fn abort_transfer(
        &mut self,
        player_id: &str,
        transaction_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let player_id = require_id("player_id", player_id)?;
        self.bind_player(&player_id)?;
        let transaction_id = require_op_id("transaction_id", transaction_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        if self.applied.contains(&transaction_id) {
            return Ok(());
        }
        if let Some(transfer) = self.transfers.get(&transfer_id) {
            if transfer.phase == "committed" || transfer.phase == "aborted" {
                self.tx_recorded(transaction_id)
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            if !transfer.hold_id.is_empty() {
                if let Some(hold) = self.holds.get(&transfer.hold_id).cloned() {
                    self.hold_released(transaction_id.clone(), hold)
                        .map_err(|e| e.to_string())?;
                }
            }
        } else if let Some(hold) = self.holds.get(&transfer_id).cloned() {
            self.hold_released(transaction_id.clone(), hold)
                .map_err(|e| e.to_string())?;
        } else {
            self.hold_tombstoned(
                player_id.clone(),
                transaction_id.clone(),
                transfer_id.clone(),
            )
            .map_err(|e| e.to_string())?;
        }
        self.transfer_aborted(player_id, transaction_id, transfer_id)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Capture the committed hold.
    pub fn finalize_capture(
        &mut self,
        player_id: &str,
        transaction_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        self.require_wallet(&require_id("player_id", player_id)?)?;
        let transfer = self
            .transfers
            .get(transfer_id)
            .cloned()
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase != "committed" {
            return Err("transfer is not committed".into());
        }
        if transfer.captured {
            return Ok(());
        }
        self.capture_hold(
            "admin",
            WalletHoldRefInput {
                player_id: player_id.into(),
                transaction_id: transaction_id.into(),
                hold_id: transfer.hold_id,
            },
        )?;
        self.transfer_captured(transaction_id.into(), transfer_id.into())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Credit the committed incoming amount.
    pub fn finalize_credit(
        &mut self,
        player_id: &str,
        transaction_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        self.require_wallet(&require_id("player_id", player_id)?)?;
        let transfer = self
            .transfers
            .get(transfer_id)
            .cloned()
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase != "committed" {
            return Err("transfer is not committed".into());
        }
        if transfer.credited {
            return Ok(());
        }
        if transfer.credit_amount > 0 {
            self.credit(
                "admin",
                WalletAmountInput {
                    player_id: player_id.into(),
                    transaction_id: transaction_id.into(),
                    currency: transfer.credit_currency,
                    amount: transfer.credit_amount,
                },
            )?;
        }
        self.transfer_credited(transaction_id.into(), transfer_id.into())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Commit, capture, and credit a prepared transfer. Idempotent recovery
    /// after the session commit decision.
    pub fn recover_transfer(
        &mut self,
        player_id: &str,
        transaction_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let transaction_id = require_op_id("transaction_id", transaction_id)?;
        self.commit_transfer(player_id, &format!("{transaction_id}:c"), transfer_id)?;
        self.finalize_capture(player_id, &format!("{transaction_id}:p"), transfer_id)?;
        self.finalize_credit(player_id, &format!("{transaction_id}:r"), transfer_id)
    }

    fn record(
        &mut self,
        transaction_id: String,
        currency: String,
        debit_account: &str,
        credit_account: &str,
        amount: u64,
    ) {
        self.applied.insert(transaction_id.clone());
        self.ledger.push(LedgerEntry {
            transaction_id,
            currency,
            debit_account: debit_account.into(),
            credit_account: credit_account.into(),
            amount,
        });
    }
}

/// Credit / debit input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WalletAmountInput {
    /// Wallet owner.
    pub player_id: String,
    /// Idempotency id.
    pub transaction_id: String,
    /// Currency.
    pub currency: String,
    /// Amount.
    pub amount: u64,
}

/// Hold input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WalletHoldInput {
    /// Wallet owner.
    pub player_id: String,
    /// Idempotency id.
    pub transaction_id: String,
    /// Hold id.
    pub hold_id: String,
    /// Currency.
    pub currency: String,
    /// Amount (`0` is a no-op success, used by settlement of item-only trades).
    pub amount: u64,
}

/// Capture / release input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WalletHoldRefInput {
    /// Wallet owner.
    pub player_id: String,
    /// Idempotency id.
    pub transaction_id: String,
    /// Hold id.
    pub hold_id: String,
}

/// Prepare wallet settlement (transport).
pub const PREPARE_TRANSFER: &str = "wallet.prepare_transfer";
/// Commit wallet settlement (transport).
pub const COMMIT_TRANSFER: &str = "wallet.commit_transfer";
/// Abort wallet settlement (transport).
pub const ABORT_TRANSFER: &str = "wallet.abort_transfer";
/// Capture committed hold (transport).
pub const FINALIZE_CAPTURE: &str = "wallet.finalize_capture";
/// Credit committed proceeds (transport).
pub const FINALIZE_CREDIT: &str = "wallet.finalize_credit";
/// Commit, capture, and credit after the session decision (transport).
pub const RECOVER_TRANSFER: &str = "wallet.recover_transfer";

/// Transport input for wallet settlement.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct WalletTransferInput {
    /// Wallet owner.
    pub player_id: String,
    /// Idempotency id.
    pub transaction_id: String,
    /// Transfer id.
    pub transfer_id: String,
    /// Currency to hold.
    pub hold_currency: String,
    /// Amount to hold.
    pub hold_amount: u64,
    /// Currency to credit.
    pub credit_currency: String,
    /// Amount to credit.
    pub credit_amount: u64,
}

/// Wallet settlement receipt.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::command::CommandOutput,
)]
pub struct WalletTransferReceipt {
    /// Owner.
    pub player_id: String,
    /// Transfer id.
    pub transfer_id: String,
}

async fn handle_wallet_transfer(
    ctx: &CausalCommandContext<'_, Wallet>,
    input: WalletTransferInput,
) -> Result<PreparedCommand<Succeeded<WalletTransferReceipt>>, HandlerError> {
    let reply = SagaReply::from_session(ctx.session()).map_err(rejected)?;
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let mut wallet = match ctx.get(&player_id).await? {
        Some(wallet) => wallet,
        None => ctx.repo().create(),
    };
    let outcome = match ctx.command_name() {
        PREPARE_TRANSFER => wallet.prepare_transfer(&input),
        COMMIT_TRANSFER => {
            wallet.commit_transfer(&input.player_id, &input.transaction_id, &input.transfer_id)
        }
        ABORT_TRANSFER => {
            wallet.abort_transfer(&input.player_id, &input.transaction_id, &input.transfer_id)
        }
        FINALIZE_CAPTURE => {
            wallet.finalize_capture(&input.player_id, &input.transaction_id, &input.transfer_id)
        }
        FINALIZE_CREDIT => {
            wallet.finalize_credit(&input.player_id, &input.transaction_id, &input.transfer_id)
        }
        RECOVER_TRANSFER => {
            wallet.recover_transfer(&input.player_id, &input.transaction_id, &input.transfer_id)
        }
        other => Err(format!("unknown wallet transfer command {other}")),
    };
    let receipt = WalletTransferReceipt {
        player_id,
        transfer_id: input.transfer_id,
    };
    let reply = match &outcome {
        Ok(()) => reply.succeeded_json(&receipt),
        Err(reason) => reply.failed(reason.clone()),
    }
    .map_err(rejected)?;
    ctx.publish_events()
        .outbox(reply)
        .commit(wallet)?
        .succeeded(receipt)
}

macro_rules! wallet_transfer_command {
    ($name:ident, $command:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Wallet> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<
                        WalletTransferInput,
                        Succeeded<WalletTransferReceipt>,
                    >($command))
                    .roles([TRANSPORT_ROLE])
                    .shard_by(|input: &WalletTransferInput| input.player_id.clone())
                    .handle(handle_wallet_transfer)
            }
        }
    };
}

wallet_transfer_command!(PrepareWalletTransfer, PREPARE_TRANSFER);
wallet_transfer_command!(CommitWalletTransfer, COMMIT_TRANSFER);
wallet_transfer_command!(AbortWalletTransfer, ABORT_TRANSFER);
wallet_transfer_command!(FinalizeCapture, FINALIZE_CAPTURE);
wallet_transfer_command!(FinalizeCredit, FINALIZE_CREDIT);
wallet_transfer_command!(RecoverWalletTransfer, RECOVER_TRANSFER);

/// Install every wallet command on service routes.
pub fn install_wallet<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Wallet> + Send + Sync + 'static,
{
    routes
        .mount(Credit)
        .mount(Debit)
        .mount(Hold)
        .mount(CaptureHold)
        .mount(ReleaseHold)
        .mount(PrepareWalletTransfer)
        .mount(CommitWalletTransfer)
        .mount(AbortWalletTransfer)
        .mount(FinalizeCapture)
        .mount(FinalizeCredit)
        .mount(RecoverWalletTransfer)
}

/// Mount every wallet command.
pub fn mount_wallet(cell: AggregateCell<Wallet>) -> AggregateCell<Wallet> {
    cell.mount(Credit)
        .mount(Debit)
        .mount(Hold)
        .mount(CaptureHold)
        .mount(ReleaseHold)
        .mount(PrepareWalletTransfer)
        .mount(CommitWalletTransfer)
        .mount(AbortWalletTransfer)
        .mount(FinalizeCapture)
        .mount(FinalizeCredit)
        .mount(RecoverWalletTransfer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn funded() -> Wallet {
        let mut wallet = Wallet::default();
        wallet
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "mint-1".into(),
                    currency: "gold".into(),
                    amount: 100,
                },
            )
            .unwrap();
        wallet
    }

    #[test]
    fn credit_and_debit_are_idempotent_and_reject_overdrafts() {
        let mut wallet = funded();
        wallet
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "mint-1".into(),
                    currency: "gold".into(),
                    amount: 100,
                },
            )
            .unwrap();
        assert_eq!(wallet.available("gold"), 100);
        wallet
            .debit(
                "p1",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "spend-1".into(),
                    currency: "gold".into(),
                    amount: 40,
                },
            )
            .unwrap();
        wallet
            .debit(
                "p1",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "spend-1".into(),
                    currency: "gold".into(),
                    amount: 40,
                },
            )
            .unwrap();
        assert_eq!(wallet.available("gold"), 60);
        let overdraft = wallet.debit(
            "p1",
            WalletAmountInput {
                player_id: "p1".into(),
                transaction_id: "spend-2".into(),
                currency: "gold".into(),
                amount: 61,
            },
        );
        assert_eq!(overdraft.unwrap_err(), "insufficient funds");
        assert_eq!(wallet.available("gold"), 60);
        assert_eq!(wallet.ledger().len(), 2);
        assert_eq!(wallet.ledger()[0].debit_account, ACCOUNT_EXTERNAL);
        assert_eq!(wallet.ledger()[1].credit_account, ACCOUNT_EXTERNAL);
        let stolen = wallet.debit(
            "p2",
            WalletAmountInput {
                player_id: "p1".into(),
                transaction_id: "spend-stolen".into(),
                currency: "gold".into(),
                amount: 1,
            },
        );
        assert!(stolen.unwrap_err().contains("not your wallet"));
        assert_eq!(wallet.available("gold"), 60);
    }

    #[test]
    fn holds_move_available_to_held_and_capture_or_release() {
        let mut wallet = funded();
        wallet
            .hold(
                "p1",
                WalletHoldInput {
                    player_id: "p1".into(),
                    transaction_id: "h1".into(),
                    hold_id: "trade-1".into(),
                    currency: "gold".into(),
                    amount: 25,
                },
            )
            .unwrap();
        assert_eq!(wallet.available("gold"), 75);
        assert_eq!(wallet.held_balance("gold"), 25);
        let overdraft = wallet.debit(
            "p1",
            WalletAmountInput {
                player_id: "p1".into(),
                transaction_id: "spend-held".into(),
                currency: "gold".into(),
                amount: 80,
            },
        );
        assert!(overdraft.is_err());
        wallet
            .release_hold(
                "p1",
                WalletHoldRefInput {
                    player_id: "p1".into(),
                    transaction_id: "rel-1".into(),
                    hold_id: "trade-1".into(),
                },
            )
            .unwrap();
        assert_eq!(wallet.available("gold"), 100);
        assert_eq!(wallet.held_balance("gold"), 0);
        let late = wallet.hold(
            "p1",
            WalletHoldInput {
                player_id: "p1".into(),
                transaction_id: "h2".into(),
                hold_id: "trade-1".into(),
                currency: "gold".into(),
                amount: 10,
            },
        );
        assert!(late.unwrap_err().contains("released"));

        wallet
            .hold(
                "p1",
                WalletHoldInput {
                    player_id: "p1".into(),
                    transaction_id: "h3".into(),
                    hold_id: "auc-1".into(),
                    currency: "gold".into(),
                    amount: 30,
                },
            )
            .unwrap();
        wallet
            .capture_hold(
                "admin",
                WalletHoldRefInput {
                    player_id: "p1".into(),
                    transaction_id: "cap-1".into(),
                    hold_id: "auc-1".into(),
                },
            )
            .unwrap();
        assert_eq!(wallet.available("gold"), 70);
        assert_eq!(wallet.held_balance("gold"), 0);
    }

    #[test]
    fn release_before_hold_tombstones_the_hold_id() {
        let mut wallet = Wallet::default();
        wallet
            .release_hold(
                "p1",
                WalletHoldRefInput {
                    player_id: "p1".into(),
                    transaction_id: "rel-early".into(),
                    hold_id: "late-hold".into(),
                },
            )
            .unwrap();
        wallet
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: "p1".into(),
                    transaction_id: "mint".into(),
                    currency: "gems".into(),
                    amount: 5,
                },
            )
            .unwrap();
        let late = wallet.hold(
            "p1",
            WalletHoldInput {
                player_id: "p1".into(),
                transaction_id: "h-late".into(),
                hold_id: "late-hold".into(),
                currency: "gems".into(),
                amount: 1,
            },
        );
        assert!(late.unwrap_err().contains("released"));
    }
}
