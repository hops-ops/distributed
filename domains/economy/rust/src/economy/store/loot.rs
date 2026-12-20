//! Deterministic loot rolls with an explicit recorded seed.

#![allow(missing_docs)]

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_id, LOOT_ENTRIES_MAX};

/// Aggregate type (cell `LootRoll:{roll_id}`).
pub const LOOT_ROLL: &str = "LootRoll";

/// One weighted loot entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LootEntry {
    /// Item definition.
    pub item_def_id: String,
    /// Relative weight.
    pub weight: u32,
    /// Quantity granted.
    pub quantity: u32,
}

/// Result of a deterministic roll.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LootRollResult {
    /// Seed used.
    pub seed: u64,
    /// Chosen item.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Index in the table.
    pub index: u32,
}

/// Auditable loot roll.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct LootRoll {
    entity: Entity,
    roll_id: String,
    table_id: String,
    player_id: String,
    seed: u64,
    result: LootRollResult,
}

/// Post-transition roll: one `loot_rolls` row.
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
pub struct LootRollState {
    /// Roll id.
    pub roll_id: String,
    /// Table id.
    pub table_id: String,
    /// Player.
    pub player_id: String,
    /// Explicit seed.
    pub seed: u64,
    /// Chosen item.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Table index.
    pub index: u32,
}

impl From<&LootRoll> for LootRollState {
    fn from(roll: &LootRoll) -> Self {
        Self {
            roll_id: roll.roll_id.clone(),
            table_id: roll.table_id.clone(),
            player_id: roll.player_id.clone(),
            seed: roll.seed,
            item_def_id: roll.result.item_def_id.clone(),
            quantity: roll.result.quantity,
            index: roll.result.index,
        }
    }
}

/// Deterministic SplitMix64 step.
pub fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Weighted roll. The same `(seed, entries)` always yields the same result.
pub fn roll_loot(seed: u64, entries: &[LootEntry]) -> Result<LootRollResult, String> {
    if entries.is_empty() {
        return Err("loot table is empty".into());
    }
    if entries.len() > LOOT_ENTRIES_MAX {
        return Err(format!("at most {LOOT_ENTRIES_MAX} loot entries"));
    }
    let total: u64 = entries.iter().map(|entry| u64::from(entry.weight)).sum();
    if total == 0 {
        return Err("loot table weights must sum to at least 1".into());
    }
    let mut state = seed;
    let pick = splitmix64(&mut state) % total;
    let mut cursor = 0_u64;
    for (index, entry) in entries.iter().enumerate() {
        cursor += u64::from(entry.weight);
        if pick < cursor {
            return Ok(LootRollResult {
                seed,
                item_def_id: entry.item_def_id.clone(),
                quantity: entry.quantity.max(1),
                index: index as u32,
            });
        }
    }
    Err("loot roll failed to select an entry".into())
}

#[sourced(
    entity,
    aggregate_type = "LootRoll",
    events = "LootRollEvent",
    domain_state = LootRollState
)]
impl LootRoll {
    /// Record a roll. The seed is stored on the event. A second roll with the
    /// same id is a no-op that returns the original result.
    #[command(
        "loot.roll",
        shard = roll_id,
        load = or_create,
        outcome = succeeded,
        roles = ["player", "admin"]
    )]
    pub fn roll(
        &mut self,
        #[principal] actor: &str,
        input: RollLootInput,
    ) -> Result<LootRollState, String> {
        if !self.roll_id.is_empty() {
            return Ok(self.state());
        }
        let roll_id = require_id("roll_id", &input.roll_id)?;
        let table_id = require_id("table_id", &input.table_id)?;
        let player_id = if input.player_id.trim().is_empty() {
            require_id("player_id", actor)?
        } else {
            require_id("player_id", &input.player_id)?
        };
        let entries: Vec<LootEntry> = input
            .entries
            .iter()
            .map(|entry| LootEntry {
                item_def_id: entry.item_def_id.clone(),
                weight: entry.weight,
                quantity: entry.quantity,
            })
            .collect();
        let result = roll_loot(input.seed, &entries)?;
        self.rolled(roll_id, table_id, player_id, input.seed, result)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    #[event("loot.rolled", version = 1, domain)]
    fn rolled(
        &mut self,
        roll_id: String,
        table_id: String,
        player_id: String,
        seed: u64,
        result: LootRollResult,
    ) {
        self.entity.set_id(&roll_id);
        self.roll_id = roll_id;
        self.table_id = table_id;
        self.player_id = player_id;
        self.seed = seed;
        self.result = result;
    }
}

impl LootRoll {
    /// Outward state.
    pub fn state(&self) -> LootRollState {
        LootRollState::from(self)
    }
}

/// Loot entry input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LootEntryInput {
    /// Item definition.
    pub item_def_id: String,
    /// Weight.
    pub weight: u32,
    /// Quantity.
    pub quantity: u32,
}

/// Roll input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RollLootInput {
    /// Roll id.
    pub roll_id: String,
    /// Table id.
    pub table_id: String,
    /// Player (defaults to principal).
    pub player_id: String,
    /// Explicit seed.
    pub seed: u64,
    /// Table entries (copied onto the roll so the result stays auditable if
    /// the catalog later changes).
    pub entries: Vec<LootEntryInput>,
}

/// Install loot roll commands on service routes.
pub fn install_loot_roll<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = LootRoll> + Send + Sync + 'static,
{
    routes.mount(Roll)
}

/// Mount loot roll commands.
pub fn mount_loot_roll(cell: AggregateCell<LootRoll>) -> AggregateCell<LootRoll> {
    cell.mount(Roll)
}

/// Roll command name.
pub const ROLL_LOOT: &str = Roll::COMMAND;
