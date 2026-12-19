//! Promo and creator redemption codes.

#![allow(missing_docs)]

use std::collections::BTreeSet;

use distributed::microsvc::cell_host::AggregateCell;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_currency, require_id};

/// Aggregate type (cell `RedemptionCode:{code_id}`).
pub const REDEMPTION_CODE: &str = "RedemptionCode";

#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct RedemptionCode {
    entity: Entity,
    code_id: String,
    max_uses: u32,
    expires_at_ms: u64,
    reward_item_def_id: String,
    reward_quantity: u32,
    reward_currency: String,
    reward_amount: u64,
    claimed_by: BTreeSet<String>,
    uses: u32,
}

/// Post-transition code: one `redemption_codes` row.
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
pub struct RedemptionCodeState {
    /// Code id.
    pub code_id: String,
    /// Max uses (`1` = single-use).
    pub max_uses: u32,
    /// Uses so far.
    pub uses: u32,
    /// Expiry Unix ms (`0` = none).
    pub expires_at_ms: u64,
    /// Reward item.
    pub reward_item_def_id: String,
    /// Reward quantity.
    pub reward_quantity: u32,
    /// Reward currency.
    pub reward_currency: String,
    /// Reward amount.
    pub reward_amount: u64,
}

/// Event payload for creating a code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedCode {
    /// Code id.
    pub code_id: String,
    /// Max uses.
    pub max_uses: u32,
    /// Expiry.
    pub expires_at_ms: u64,
    /// Reward item.
    pub reward_item_def_id: String,
    /// Reward quantity.
    pub reward_quantity: u32,
    /// Reward currency.
    pub reward_currency: String,
    /// Reward amount.
    pub reward_amount: u64,
}

impl From<&RedemptionCode> for RedemptionCodeState {
    fn from(code: &RedemptionCode) -> Self {
        Self {
            code_id: code.code_id.clone(),
            max_uses: code.max_uses,
            uses: code.uses,
            expires_at_ms: code.expires_at_ms,
            reward_item_def_id: code.reward_item_def_id.clone(),
            reward_quantity: code.reward_quantity,
            reward_currency: code.reward_currency.clone(),
            reward_amount: code.reward_amount,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "RedemptionCode",
    events = "RedemptionCodeEvent",
    domain_state = RedemptionCodeState
)]
impl RedemptionCode {
    /// Create a code.
    #[command(
        "code.create",
        shard = code_id,
        load = create,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn create(
        &mut self,
        #[principal] _admin: &str,
        input: CreateCodeInput,
    ) -> Result<RedemptionCodeState, String> {
        if !self.code_id.is_empty() {
            return Err("code already exists".into());
        }
        let code_id = require_id("code_id", &input.code_id)?;
        if input.max_uses == 0 {
            return Err("max_uses must be at least 1".into());
        }
        let reward_item = if input.reward_item_def_id.trim().is_empty() {
            String::new()
        } else {
            require_id("reward_item_def_id", &input.reward_item_def_id)?
        };
        let reward_currency = if input.reward_amount == 0 {
            String::new()
        } else {
            require_currency(&input.reward_currency)?
        };
        if reward_item.is_empty() && input.reward_amount == 0 {
            return Err("code must grant an item or currency".into());
        }
        self.created(CreatedCode {
            code_id,
            max_uses: input.max_uses,
            expires_at_ms: input.expires_at_ms,
            reward_item_def_id: reward_item,
            reward_quantity: input.reward_quantity.max(1),
            reward_currency,
            reward_amount: input.reward_amount,
        })
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Claim the code. The same player claiming again is a no-op.
    #[command(
        "code.claim",
        shard = code_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn claim(
        &mut self,
        #[principal] player: &str,
        input: ClaimCodeInput,
    ) -> Result<RedemptionCodeState, String> {
        let now_ms = input.now_ms;
        self.claim_at(player, input, now_ms)
    }

    /// Claim using an explicit clock.
    pub fn claim_at(
        &mut self,
        player: &str,
        input: ClaimCodeInput,
        now_ms: u64,
    ) -> Result<RedemptionCodeState, String> {
        let _ = input;
        if self.code_id.is_empty() {
            return Err("code does not exist".into());
        }
        let player_id = require_id("player_id", player)?;
        if self.claimed_by.contains(&player_id) {
            return Ok(self.state());
        }
        if self.expires_at_ms > 0 && now_ms >= self.expires_at_ms {
            return Err("code has expired".into());
        }
        if self.uses >= self.max_uses {
            return Err("code has no remaining uses".into());
        }
        self.claimed(player_id).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("code.created", version = 1, domain)]
    fn created(&mut self, created: CreatedCode) {
        self.entity.set_id(&created.code_id);
        self.code_id = created.code_id;
        self.max_uses = created.max_uses;
        self.expires_at_ms = created.expires_at_ms;
        self.reward_item_def_id = created.reward_item_def_id;
        self.reward_quantity = created.reward_quantity;
        self.reward_currency = created.reward_currency;
        self.reward_amount = created.reward_amount;
    }

    #[event("code.claimed", version = 1, domain)]
    fn claimed(&mut self, player_id: String) {
        self.claimed_by.insert(player_id);
        self.uses += 1;
    }
}

impl RedemptionCode {
    /// Outward state.
    pub fn state(&self) -> RedemptionCodeState {
        RedemptionCodeState::from(self)
    }
}

/// Create code input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CreateCodeInput {
    /// Code id.
    pub code_id: String,
    /// Max uses.
    pub max_uses: u32,
    /// Expiry Unix ms.
    pub expires_at_ms: u64,
    /// Reward item.
    pub reward_item_def_id: String,
    /// Reward quantity.
    pub reward_quantity: u32,
    /// Reward currency.
    pub reward_currency: String,
    /// Reward amount.
    pub reward_amount: u64,
}

/// Claim input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ClaimCodeInput {
    /// Code id.
    pub code_id: String,
    /// Clock (tests).
    pub now_ms: u64,
}

/// Mount redemption code commands.
pub fn mount_redemption_code(cell: AggregateCell<RedemptionCode>) -> AggregateCell<RedemptionCode> {
    cell.mount(Create).mount(Claim)
}

/// Create code command name.
pub const CREATE_CODE: &str = Create::COMMAND;
/// Claim command name.
pub const CLAIM_CODE: &str = Claim::COMMAND;
