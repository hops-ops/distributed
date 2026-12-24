//! Per-player inventory: stackable items, unique instances, equipment, escrow locks.
//!
//! One [`Inventory`] per principal (`Inventory:{player_id}`). Every mutating
//! command is keyed by an `op_id` so a retry never duplicates or double-spends
//! items. Locked quantity is escrow for trade and auction settlement.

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

use crate::error::{
    require_id, require_op_id, require_quantity, require_slot, INVENTORY_SLOTS_MAX, OFFER_LINES_MAX,
};

/// Aggregate type (cell `Inventory:{player_id}`).
pub const INVENTORY: &str = "Inventory";
/// Grant stackable or unique items.
pub const GRANT: &str = Grant::COMMAND;
/// Consume stackable or unique items.
pub const CONSUME: &str = Consume::COMMAND;
/// Lock items for trade or auction escrow.
pub const LOCK: &str = Lock::COMMAND;
/// Unlock a previous escrow lock.
pub const UNLOCK: &str = Unlock::COMMAND;
/// Equip a unique instance.
pub const EQUIP: &str = Equip::COMMAND;
/// Unequip a slot.
pub const UNEQUIP: &str = Unequip::COMMAND;
/// Atomically consume ingredients and grant the output.
pub const CRAFT: &str = Craft::COMMAND;
/// Consume everything held under a lock (settlement).
pub const DELIVER_LOCKED: &str = DeliverLocked::COMMAND;

/// One stackable item definition held by the player.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStack {
    /// Item definition id.
    pub item_def_id: String,
    /// Unlocked quantity.
    pub quantity: u32,
    /// Quantity held in escrow.
    pub locked: u32,
    /// Maximum quantity of this stack.
    pub stack_cap: u32,
}

/// One unique item instance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemInstance {
    /// Instance id.
    pub instance_id: String,
    /// Item definition id.
    pub item_def_id: String,
    /// Remaining durability.
    pub durability: u32,
    /// Free-form attributes as a JSON object string.
    pub attributes_json: String,
    /// Soulbound items cannot be locked for trade or auction.
    pub soulbound: bool,
    /// Lock id holding this instance, if any.
    pub lock_id: String,
    /// Equipment slot, if equipped.
    pub equipped_slot: String,
}

/// One escrow lock over stacks and/or unique instances.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryLock {
    /// Lock id.
    pub lock_id: String,
    /// Stack quantities held by this lock (`item_def_id` → quantity).
    pub stacks: BTreeMap<String, u32>,
    /// Unique instance ids held by this lock.
    pub instances: Vec<String>,
}

/// One player's inventory.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Inventory {
    entity: Entity,
    player_id: String,
    stacks: BTreeMap<String, ItemStack>,
    instances: BTreeMap<String, ItemInstance>,
    equipment: BTreeMap<String, String>,
    locks: BTreeMap<String, InventoryLock>,
    /// Unlock tombstones: a late lock with this id is rejected.
    tombstones: BTreeSet<String>,
    applied_ops: BTreeSet<String>,
    /// Delivery evidence keyed by the lock that consumed the escrow.
    deliveries: BTreeMap<String, GrantedItems>,
    /// `op_id` → lock id for a completed delivery.
    delivery_ops: BTreeMap<String, String>,
    /// Settlement transfers keyed by transfer id.
    transfers: BTreeMap<String, InventoryTransfer>,
    /// Incoming capacity reserved by transfer id.
    reservations: BTreeMap<String, GrantedItems>,
}

/// Transfer is prepared: assets or capacity are reserved.
pub const TRANSFER_PREPARED: &str = "prepared";
/// Transfer commit is durable; abort must not restore assets.
pub const TRANSFER_COMMITTED: &str = "committed";
/// Transfer was aborted before commit.
pub const TRANSFER_ABORTED: &str = "aborted";

/// One inventory side of a trade settlement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryTransfer {
    /// Transfer / trade id.
    pub transfer_id: String,
    /// `prepared`, `committed`, or `aborted`.
    pub phase: String,
    /// Outgoing escrow lock, if this side offered items.
    pub lock_id: String,
    /// Items this inventory will receive.
    pub incoming: GrantedItems,
    /// Items this inventory locked to send.
    pub outgoing: GrantedItems,
    /// Outgoing escrow has been delivered.
    pub outgoing_done: bool,
    /// Incoming grant has been applied.
    pub incoming_done: bool,
}

/// Post-transition inventory: one `inventories` read-model row.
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
pub struct InventoryState {
    /// Principal.
    pub player_id: String,
    /// Stacks as JSON.
    pub stacks_json: String,
    /// Unique instances as JSON.
    pub instances_json: String,
    /// Equipment map as JSON (`slot` → `instance_id`).
    pub equipment_json: String,
    /// Active locks as JSON.
    pub locks_json: String,
    /// Distinct stack definitions.
    pub stack_count: u32,
    /// Unique instance count.
    pub instance_count: u32,
}

impl From<&Inventory> for InventoryState {
    fn from(inventory: &Inventory) -> Self {
        Self {
            player_id: inventory.player_id.clone(),
            stacks_json: serde_json::to_string(&inventory.stacks).unwrap_or_else(|_| "{}".into()),
            instances_json: serde_json::to_string(&inventory.instances)
                .unwrap_or_else(|_| "{}".into()),
            equipment_json: serde_json::to_string(&inventory.equipment)
                .unwrap_or_else(|_| "{}".into()),
            locks_json: serde_json::to_string(&inventory.locks).unwrap_or_else(|_| "{}".into()),
            stack_count: inventory.stacks.len() as u32,
            instance_count: inventory.instances.len() as u32,
        }
    }
}

/// Event payload for a grant.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedItems {
    /// Stackable grants.
    pub stacks: Vec<StackGrant>,
    /// Unique grants.
    pub instances: Vec<ItemInstance>,
}

/// One stackable grant line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackGrant {
    /// Item definition.
    pub item_def_id: String,
    /// Quantity granted.
    pub quantity: u32,
    /// Stack cap recorded on first grant of this definition.
    pub stack_cap: u32,
}

/// Event payload for a consume.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsumedItems {
    /// Stackable consumes.
    pub stacks: Vec<StackConsume>,
    /// Unique instance ids consumed.
    pub instances: Vec<String>,
}

/// One stackable consume line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackConsume {
    /// Item definition.
    pub item_def_id: String,
    /// Quantity consumed.
    pub quantity: u32,
}

#[sourced(
    entity,
    aggregate_type = "Inventory",
    events = "InventoryEvent",
    domain_state = InventoryState
)]
impl Inventory {
    /// Grant items. The same `op_id` is a no-op.
    #[command(
        "inventory.grant",
        shard = player_id,
        load = or_create,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn grant(
        &mut self,
        #[principal] _admin: &str,
        input: GrantItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        self.bind_player(&player_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        let granted = self.plan_grant(&input)?;
        if granted.stacks.is_empty() && granted.instances.is_empty() {
            if self.player_id.is_empty() {
                self.items_granted(player_id, op_id, granted)
                    .map_err(|e| e.to_string())?;
            } else {
                self.op_recorded(op_id).map_err(|e| e.to_string())?;
            }
            return Ok(self.state());
        }
        self.items_granted(player_id, op_id, granted)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Consume items. The same `op_id` is a no-op. Locked quantity is unavailable.
    #[command(
        "inventory.consume",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn consume(
        &mut self,
        #[principal] principal: &str,
        input: ConsumeItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        let consumed = self.plan_consume(&input)?;
        self.items_consumed(op_id, consumed)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Lock items under `lock_id`. The same `op_id` is a no-op. A tombstoned
    /// lock id is rejected so a late lock after unlock cannot escrow items.
    #[command(
        "inventory.lock",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn lock(
        &mut self,
        #[principal] principal: &str,
        input: LockItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        let lock_id = require_op_id("lock_id", &input.lock_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        if self.tombstones.contains(&lock_id) {
            return Err("lock was cancelled".into());
        }
        if let Some(existing) = self.locks.get(&lock_id) {
            let planned = self.plan_lock(&input)?;
            if existing == &planned {
                self.op_recorded(op_id).map_err(|e| e.to_string())?;
                return Ok(self.state());
            }
            return Err("lock_id already held with different items".into());
        }
        let planned = self.plan_lock(&input)?;
        if planned.stacks.is_empty() && planned.instances.is_empty() {
            self.op_recorded(op_id).map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        self.items_locked(op_id, planned)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unlock `lock_id`. Missing lock records a tombstone (idempotent).
    #[command(
        "inventory.unlock",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unlock(
        &mut self,
        #[principal] principal: &str,
        input: UnlockItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.bind_player(&player_id)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        let lock_id = require_op_id("lock_id", &input.lock_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        if !self.locks.contains_key(&lock_id) {
            self.lock_tombstoned(player_id, op_id, lock_id)
                .map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        self.items_unlocked(op_id, lock_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Equip a unique instance into `slot`. Soulbound and unlocked only as owned.
    #[command(
        "inventory.equip",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn equip(
        &mut self,
        #[principal] principal: &str,
        input: EquipItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        let instance_id = require_id("instance_id", &input.instance_id)?;
        let slot = require_slot(&input.slot)?;
        let instance = self
            .instances
            .get(&instance_id)
            .ok_or_else(|| "unknown instance".to_string())?;
        if !instance.lock_id.is_empty() {
            return Err("instance is locked".into());
        }
        if instance.equipped_slot == slot {
            self.op_recorded(op_id).map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        if !instance.equipped_slot.is_empty() {
            return Err("instance is already equipped".into());
        }
        self.item_equipped(op_id, instance_id, slot)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Unequip `slot`. Empty slot is a no-op after recording `op_id`.
    #[command(
        "inventory.unequip",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn unequip(
        &mut self,
        #[principal] principal: &str,
        input: UnequipItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        let slot = require_slot(&input.slot)?;
        if !self.equipment.contains_key(&slot) {
            self.op_recorded(op_id).map_err(|e| e.to_string())?;
            return Ok(self.state());
        }
        self.item_unequipped(op_id, slot)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Consume ingredients and grant the output in one event.
    #[command(
        "inventory.craft",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["player"]
    )]
    pub fn craft(
        &mut self,
        #[principal] principal: &str,
        input: CraftItemInput,
    ) -> Result<InventoryState, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner(principal)?;
        self.require_actor(principal, &player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        if self.already_applied(&op_id) {
            return Ok(self.state());
        }
        let consumed = self.plan_consume(&ConsumeItemInput {
            player_id: player_id.clone(),
            op_id: op_id.clone(),
            stacks: input.ingredients.clone(),
            instance_ids: input.ingredient_instance_ids.clone(),
        })?;
        let granted = self.plan_grant(&GrantItemInput {
            player_id: self.player_id.clone(),
            op_id: op_id.clone(),
            stacks: input.output_stacks.clone(),
            instances: input.output_instances.clone(),
        })?;
        self.preview_craft(&consumed, &granted)?;
        self.items_crafted(op_id, consumed, granted)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Consume every item held by `lock_id` (trade/auction settlement).
    #[command(
        "inventory.deliver_locked",
        shard = player_id,
        load = required,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn deliver_locked(
        &mut self,
        #[principal] _admin: &str,
        input: DeliverLockedInput,
    ) -> Result<DeliverLockedReceipt, String> {
        let player_id = require_id("player_id", &input.player_id)?;
        self.require_owner_id(&player_id)?;
        let op_id = require_op_id("op_id", &input.op_id)?;
        let lock_id = require_op_id("lock_id", &input.lock_id)?;
        if let Some(recorded) = self.delivery_ops.get(&op_id) {
            if recorded != &lock_id {
                return Err("op_id already delivered a different lock".into());
            }
            return self.delivery_receipt(&lock_id);
        }
        if let Some(delivered) = self.deliveries.get(&lock_id) {
            let _ = delivered;
            self.delivery_replayed(op_id, lock_id.clone())
                .map_err(|e| e.to_string())?;
            return self.delivery_receipt(&lock_id);
        }
        let Some(lock) = self.locks.get(&lock_id).cloned() else {
            if self.tombstones.contains(&lock_id) {
                return Err("lock was cancelled".into());
            }
            return Err("unknown lock".into());
        };
        let delivered = self.grant_payload_for_lock(&lock)?;
        self.locked_delivered(op_id, lock, delivered)
            .map_err(|e| e.to_string())?;
        self.delivery_receipt(&lock_id)
    }

    #[event("inventory.items_granted", version = 1, domain)]
    fn items_granted(&mut self, player_id: String, op_id: String, granted: GrantedItems) {
        if self.player_id.is_empty() {
            self.entity.set_id(&player_id);
            self.player_id = player_id;
        }
        self.apply_grant(&granted);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.items_consumed", version = 1, domain)]
    fn items_consumed(&mut self, op_id: String, consumed: ConsumedItems) {
        self.apply_consume(&consumed);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.items_locked", version = 1, domain)]
    fn items_locked(&mut self, op_id: String, lock: InventoryLock) {
        for (item_def_id, quantity) in &lock.stacks {
            if let Some(stack) = self.stacks.get_mut(item_def_id) {
                stack.quantity -= quantity;
                stack.locked += quantity;
            }
        }
        for instance_id in &lock.instances {
            if let Some(instance) = self.instances.get_mut(instance_id) {
                instance.lock_id = lock.lock_id.clone();
            }
        }
        self.locks.insert(lock.lock_id.clone(), lock);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.items_unlocked", version = 1, domain)]
    fn items_unlocked(&mut self, op_id: String, lock_id: String) {
        self.release_lock(&lock_id);
        self.tombstones.insert(lock_id);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.lock_tombstoned", version = 1, domain)]
    fn lock_tombstoned(&mut self, player_id: String, op_id: String, lock_id: String) {
        if self.player_id.is_empty() {
            self.entity.set_id(&player_id);
            self.player_id = player_id;
        }
        self.tombstones.insert(lock_id);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.item_equipped", version = 1, domain)]
    fn item_equipped(&mut self, op_id: String, instance_id: String, slot: String) {
        if let Some(previous) = self.equipment.get(&slot).cloned() {
            if let Some(instance) = self.instances.get_mut(&previous) {
                instance.equipped_slot.clear();
            }
        }
        if let Some(instance) = self.instances.get_mut(&instance_id) {
            instance.equipped_slot = slot.clone();
        }
        self.equipment.insert(slot, instance_id);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.item_unequipped", version = 1, domain)]
    fn item_unequipped(&mut self, op_id: String, slot: String) {
        if let Some(instance_id) = self.equipment.remove(&slot) {
            if let Some(instance) = self.instances.get_mut(&instance_id) {
                instance.equipped_slot.clear();
            }
        }
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.items_crafted", version = 1, domain)]
    fn items_crafted(&mut self, op_id: String, consumed: ConsumedItems, granted: GrantedItems) {
        self.apply_consume(&consumed);
        self.apply_grant(&granted);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.locked_delivered", version = 1, domain)]
    fn locked_delivered(&mut self, op_id: String, lock: InventoryLock, delivered: GrantedItems) {
        self.deliveries
            .insert(lock.lock_id.clone(), delivered.clone());
        self.delivery_ops
            .insert(op_id.clone(), lock.lock_id.clone());
        for (item_def_id, quantity) in &lock.stacks {
            if let Some(stack) = self.stacks.get_mut(item_def_id) {
                stack.locked = stack.locked.saturating_sub(*quantity);
                if stack.quantity == 0 && stack.locked == 0 {
                    self.stacks.remove(item_def_id);
                }
            }
        }
        for instance_id in &lock.instances {
            if let Some(instance) = self.instances.remove(instance_id) {
                if !instance.equipped_slot.is_empty() {
                    self.equipment.remove(&instance.equipped_slot);
                }
            }
        }
        self.locks.remove(&lock.lock_id);
        self.tombstones.insert(lock.lock_id.clone());
        if let Some(transfer) = self.transfers.get_mut(&lock.lock_id) {
            transfer.outgoing = delivered;
            transfer.outgoing_done = true;
        }
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.op_recorded", version = 1, domain)]
    fn op_recorded(&mut self, op_id: String) {
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.delivery_replayed", version = 1, domain)]
    fn delivery_replayed(&mut self, op_id: String, lock_id: String) {
        self.delivery_ops.insert(op_id.clone(), lock_id);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.transfer_prepared", version = 1, domain)]
    fn transfer_prepared(&mut self, player_id: String, op_id: String, transfer: InventoryTransfer) {
        if self.player_id.is_empty() {
            self.entity.set_id(&player_id);
            self.player_id = player_id;
        }
        if !transfer.incoming.stacks.is_empty() || !transfer.incoming.instances.is_empty() {
            self.reservations
                .insert(transfer.transfer_id.clone(), transfer.incoming.clone());
        }
        self.transfers
            .insert(transfer.transfer_id.clone(), transfer);
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.transfer_committed", version = 1, domain)]
    fn transfer_committed(&mut self, op_id: String, transfer_id: String) {
        if let Some(transfer) = self.transfers.get_mut(&transfer_id) {
            transfer.phase = TRANSFER_COMMITTED.to_string();
        }
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.transfer_aborted", version = 1, domain)]
    fn transfer_aborted(&mut self, player_id: String, op_id: String, transfer_id: String) {
        if self.player_id.is_empty() {
            self.entity.set_id(&player_id);
            self.player_id = player_id;
        }
        if let Some(transfer) = self.transfers.get(&transfer_id).cloned() {
            if !transfer.lock_id.is_empty() && self.locks.contains_key(&transfer.lock_id) {
                self.release_lock(&transfer.lock_id);
                self.tombstones.insert(transfer.lock_id);
            }
        }
        self.reservations.remove(&transfer_id);
        self.transfers.insert(
            transfer_id.clone(),
            InventoryTransfer {
                transfer_id,
                phase: TRANSFER_ABORTED.to_string(),
                ..InventoryTransfer::default()
            },
        );
        self.applied_ops.insert(op_id);
    }

    #[event("inventory.incoming_received", version = 1, domain)]
    fn incoming_received(&mut self, op_id: String, transfer_id: String, granted: GrantedItems) {
        self.reservations.remove(&transfer_id);
        self.apply_grant(&granted);
        if let Some(transfer) = self.transfers.get_mut(&transfer_id) {
            transfer.incoming_done = true;
        }
        self.applied_ops.insert(op_id);
    }
}

impl Inventory {
    /// Outward state.
    pub fn state(&self) -> InventoryState {
        InventoryState::from(self)
    }

    /// Principal.
    pub fn player_id(&self) -> &str {
        &self.player_id
    }

    /// Unlocked stack quantity.
    pub fn stack_quantity(&self, item_def_id: &str) -> u32 {
        self.stacks
            .get(item_def_id)
            .map(|stack| stack.quantity)
            .unwrap_or(0)
    }

    /// Locked stack quantity.
    pub fn stack_locked(&self, item_def_id: &str) -> u32 {
        self.stacks
            .get(item_def_id)
            .map(|stack| stack.locked)
            .unwrap_or(0)
    }

    /// Unique instance, if held.
    pub fn instance(&self, instance_id: &str) -> Option<&ItemInstance> {
        self.instances.get(instance_id)
    }

    /// Active lock, if held.
    pub fn lock_record(&self, lock_id: &str) -> Option<&InventoryLock> {
        self.locks.get(lock_id)
    }

    /// Authoritative grant payload for items currently held by `lock_id`.
    pub fn grant_payload_for_lock(&self, lock: &InventoryLock) -> Result<GrantedItems, String> {
        let mut stacks = Vec::new();
        for (item_def_id, quantity) in &lock.stacks {
            let stack_cap = self
                .stacks
                .get(item_def_id)
                .map(|stack| stack.stack_cap)
                .unwrap_or(1);
            stacks.push(StackGrant {
                item_def_id: item_def_id.clone(),
                quantity: *quantity,
                stack_cap,
            });
        }
        let mut instances = Vec::new();
        for instance_id in &lock.instances {
            let mut instance = self
                .instances
                .get(instance_id)
                .cloned()
                .ok_or_else(|| format!("locked instance {instance_id} is missing"))?;
            instance.lock_id.clear();
            instance.equipped_slot.clear();
            instances.push(instance);
        }
        Ok(GrantedItems { stacks, instances })
    }

    /// Convert a delivered payload into a grant command for `player_id`.
    pub fn grant_input(player_id: &str, op_id: &str, granted: &GrantedItems) -> GrantItemInput {
        GrantItemInput {
            player_id: player_id.into(),
            op_id: op_id.into(),
            stacks: granted
                .stacks
                .iter()
                .map(|line| StackLineInput {
                    item_def_id: line.item_def_id.clone(),
                    quantity: line.quantity,
                    stack_cap: line.stack_cap,
                })
                .collect(),
            instances: granted
                .instances
                .iter()
                .map(|instance| InstanceGrantInput {
                    instance_id: instance.instance_id.clone(),
                    item_def_id: instance.item_def_id.clone(),
                    durability: instance.durability,
                    attributes_json: instance.attributes_json.clone(),
                    soulbound: instance.soulbound,
                })
                .collect(),
        }
    }

    /// Grant payload for an active lock id.
    pub fn escrow_grant(&self, lock_id: &str) -> Result<GrantedItems, String> {
        let lock = self
            .locks
            .get(lock_id)
            .ok_or_else(|| "unknown lock".to_string())?;
        self.grant_payload_for_lock(lock)
    }

    /// Reserve outgoing items and incoming capacity for `transfer_id`.
    pub fn prepare_transfer(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
        outgoing: &LockItemInput,
        incoming: &GrantedItems,
    ) -> Result<GrantedItems, String> {
        let player_id = require_id("player_id", player_id)?;
        self.bind_player(&player_id)?;
        let op_id = require_op_id("op_id", op_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        if let Some(existing) = self.transfers.get(&transfer_id) {
            if existing.phase == TRANSFER_ABORTED {
                return Err("transfer was cancelled".into());
            }
            return Ok(existing.outgoing.clone());
        }
        if self.already_applied(&op_id) {
            return Ok(GrantedItems::default());
        }
        if !incoming.stacks.is_empty() || !incoming.instances.is_empty() {
            self.plan_incoming(incoming, Some(&transfer_id))?;
        }
        let mut locked = GrantedItems::default();
        if !outgoing.stacks.is_empty() || !outgoing.instance_ids.is_empty() {
            let lock_input = LockItemInput {
                player_id: player_id.clone(),
                op_id: op_id.clone(),
                lock_id: transfer_id.clone(),
                stacks: outgoing.stacks.clone(),
                instance_ids: outgoing.instance_ids.clone(),
            };
            let planned = self.plan_lock(&lock_input)?;
            locked = self.grant_payload_for_lock(&planned)?;
            self.items_locked(op_id.clone(), planned)
                .map_err(|e| e.to_string())?;
        }
        let transfer = InventoryTransfer {
            transfer_id: transfer_id.clone(),
            phase: TRANSFER_PREPARED.to_string(),
            lock_id: if locked.stacks.is_empty() && locked.instances.is_empty() {
                String::new()
            } else {
                transfer_id
            },
            incoming: incoming.clone(),
            outgoing: locked.clone(),
            outgoing_done: locked.stacks.is_empty() && locked.instances.is_empty(),
            incoming_done: false,
        };
        self.transfer_prepared(player_id, op_id, transfer)
            .map_err(|e| e.to_string())?;
        Ok(locked)
    }

    /// Reserve capacity for items this inventory will receive.
    pub fn reserve_incoming(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
        incoming: &GrantedItems,
    ) -> Result<(), String> {
        let player_id = require_id("player_id", player_id)?;
        self.bind_player(&player_id)?;
        let op_id = require_op_id("op_id", op_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        let transfer = self
            .transfers
            .get(&transfer_id)
            .cloned()
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase == TRANSFER_ABORTED {
            return Err("transfer was cancelled".into());
        }
        if transfer.incoming_done
            || !transfer.incoming.stacks.is_empty()
            || !transfer.incoming.instances.is_empty()
            || self.already_applied(&op_id)
        {
            return Ok(());
        }
        if incoming.stacks.is_empty() && incoming.instances.is_empty() {
            self.op_recorded(op_id).map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.plan_incoming(incoming, Some(&transfer_id))?;
        let mut updated = transfer;
        updated.incoming = incoming.clone();
        updated.incoming_done = false;
        self.transfer_prepared(player_id, op_id, updated)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Record the durable commit decision. Abort after this is a no-op.
    pub fn commit_transfer(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let player_id = require_id("player_id", player_id)?;
        self.require_owner_id(&player_id)?;
        let op_id = require_op_id("op_id", op_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        let transfer = self
            .transfers
            .get(&transfer_id)
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase == TRANSFER_ABORTED {
            return Err("transfer was cancelled".into());
        }
        if transfer.phase == TRANSFER_COMMITTED || self.already_applied(&op_id) {
            return Ok(());
        }
        self.transfer_committed(op_id, transfer_id)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Abort a prepared transfer. A committed transfer is left untouched.
    pub fn abort_transfer(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let player_id = require_id("player_id", player_id)?;
        self.bind_player(&player_id)?;
        let op_id = require_op_id("op_id", op_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        if self.already_applied(&op_id) {
            return Ok(());
        }
        if let Some(transfer) = self.transfers.get(&transfer_id) {
            if transfer.phase == TRANSFER_COMMITTED {
                self.op_recorded(op_id).map_err(|e| e.to_string())?;
                return Ok(());
            }
            if transfer.phase == TRANSFER_ABORTED {
                self.op_recorded(op_id).map_err(|e| e.to_string())?;
                return Ok(());
            }
        }
        self.transfer_aborted(player_id, op_id, transfer_id)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Deliver the committed outgoing escrow. Idempotent per transfer.
    pub fn finalize_outgoing(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
    ) -> Result<GrantedItems, String> {
        let player_id = require_id("player_id", player_id)?;
        self.require_owner_id(&player_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        let transfer = self
            .transfers
            .get(&transfer_id)
            .cloned()
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase != TRANSFER_COMMITTED {
            return Err("transfer is not committed".into());
        }
        if transfer.lock_id.is_empty() {
            return Ok(GrantedItems::default());
        }
        if let Some(delivered) = self.deliveries.get(&transfer.lock_id) {
            return Ok(delivered.clone());
        }
        self.deliver_locked(
            "admin",
            DeliverLockedInput {
                player_id,
                op_id: op_id.into(),
                lock_id: transfer.lock_id.clone(),
            },
        )?;
        self.deliveries
            .get(&transfer.lock_id)
            .cloned()
            .ok_or_else(|| "delivery was not recorded".to_string())
    }

    /// Commit and finalize a prepared transfer. Idempotent recovery after the
    /// session commit decision.
    pub fn recover_transfer(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let op_id = require_op_id("op_id", op_id)?;
        self.commit_transfer(player_id, &format!("{op_id}:c"), transfer_id)?;
        self.finalize_outgoing(player_id, &format!("{op_id}:o"), transfer_id)?;
        self.finalize_incoming(player_id, &format!("{op_id}:i"), transfer_id)
    }

    /// Grant the committed incoming reservation. Idempotent per transfer.
    pub fn finalize_incoming(
        &mut self,
        player_id: &str,
        op_id: &str,
        transfer_id: &str,
    ) -> Result<(), String> {
        let player_id = require_id("player_id", player_id)?;
        self.require_owner_id(&player_id)?;
        let op_id = require_op_id("op_id", op_id)?;
        let transfer_id = require_op_id("transfer_id", transfer_id)?;
        let transfer = self
            .transfers
            .get(&transfer_id)
            .cloned()
            .ok_or_else(|| "unknown transfer".to_string())?;
        if transfer.phase != TRANSFER_COMMITTED {
            return Err("transfer is not committed".into());
        }
        if transfer.incoming_done || self.already_applied(&op_id) {
            return Ok(());
        }
        if transfer.incoming.stacks.is_empty() && transfer.incoming.instances.is_empty() {
            self.op_recorded(op_id).map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.plan_incoming(&transfer.incoming, Some(&transfer_id))?;
        self.incoming_received(op_id, transfer_id, transfer.incoming)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn reserved_quantity(&self, item_def_id: &str, except: Option<&str>) -> u32 {
        self.reservations
            .iter()
            .filter(|(transfer_id, _)| except != Some(transfer_id.as_str()))
            .flat_map(|(_, granted)| granted.stacks.iter())
            .filter(|line| line.item_def_id == item_def_id)
            .map(|line| line.quantity)
            .sum()
    }

    fn reserved_new_stacks(&self, except: Option<&str>) -> usize {
        self.reservations
            .iter()
            .filter(|(transfer_id, _)| except != Some(transfer_id.as_str()))
            .flat_map(|(_, granted)| granted.stacks.iter())
            .filter(|line| !self.stacks.contains_key(&line.item_def_id))
            .count()
    }

    fn reserved_instances(&self, except: Option<&str>) -> usize {
        self.reservations
            .iter()
            .filter(|(transfer_id, _)| except != Some(transfer_id.as_str()))
            .map(|(_, granted)| granted.instances.len())
            .sum()
    }

    fn plan_incoming(&self, incoming: &GrantedItems, except: Option<&str>) -> Result<(), String> {
        for line in &incoming.stacks {
            let current = self.stacks.get(&line.item_def_id);
            let cap = current
                .map(|stack| stack.stack_cap)
                .unwrap_or(line.stack_cap);
            let held = current
                .map(|stack| stack.quantity + stack.locked)
                .unwrap_or(0);
            let reserved = self.reserved_quantity(&line.item_def_id, except);
            if held + reserved + line.quantity > cap {
                return Err(format!("stack {} exceeds cap {cap}", line.item_def_id));
            }
        }
        let new_instances = incoming.instances.len();
        if self.instances.len() + self.reserved_instances(except) + new_instances
            > INVENTORY_SLOTS_MAX
        {
            return Err(format!("inventory is full ({INVENTORY_SLOTS_MAX})"));
        }
        Ok(())
    }

    /// Delivery receipt for the lock that consumed the escrow.
    pub fn delivery_receipt(&self, lock_id: &str) -> Result<DeliverLockedReceipt, String> {
        let delivered = self
            .deliveries
            .get(lock_id)
            .ok_or_else(|| format!("no delivery recorded for lock {lock_id}"))?;
        Ok(DeliverLockedReceipt {
            player_id: self.player_id.clone(),
            delivered_json: serde_json::to_string(delivered).unwrap_or_else(|_| "{}".into()),
        })
    }

    /// Recorded delivery for `lock_id`, if that escrow was consumed.
    pub fn delivery(&self, lock_id: &str) -> Option<&GrantedItems> {
        self.deliveries.get(lock_id)
    }

    /// Settlement transfer, if recorded.
    pub fn transfer(&self, transfer_id: &str) -> Option<&InventoryTransfer> {
        self.transfers.get(transfer_id)
    }

    fn already_applied(&self, op_id: &str) -> bool {
        self.applied_ops.contains(op_id)
    }

    fn bind_player(&self, player_id: &str) -> Result<(), String> {
        if self.player_id.is_empty() || self.player_id == player_id {
            Ok(())
        } else {
            Err("inventory belongs to another player".into())
        }
    }

    fn require_owner(&self, principal: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("inventory is not open".into())
        } else if self.player_id != principal {
            Err("not your inventory".into())
        } else {
            Ok(())
        }
    }

    fn require_owner_id(&self, player_id: &str) -> Result<(), String> {
        if self.player_id.is_empty() {
            Err("inventory is not open".into())
        } else if self.player_id != player_id {
            Err("inventory belongs to another player".into())
        } else {
            Ok(())
        }
    }

    fn require_actor(&self, actor: &str, player_id: &str) -> Result<(), String> {
        if actor == player_id {
            Ok(())
        } else {
            Err("not your inventory".into())
        }
    }

    fn plan_grant(&self, input: &GrantItemInput) -> Result<GrantedItems, String> {
        if input.stacks.is_empty() && input.instances.is_empty() {
            return Ok(GrantedItems::default());
        }
        if input.stacks.len() + input.instances.len() > OFFER_LINES_MAX {
            return Err(format!("at most {OFFER_LINES_MAX} grant lines"));
        }
        let mut stacks = Vec::new();
        for line in &input.stacks {
            let item_def_id = require_id("item_def_id", &line.item_def_id)?;
            let quantity = require_quantity(line.quantity)?;
            let stack_cap = if line.stack_cap == 0 {
                return Err("stack_cap must be at least 1".into());
            } else {
                line.stack_cap
            };
            let current = self.stacks.get(&item_def_id);
            let cap = current.map(|stack| stack.stack_cap).unwrap_or(stack_cap);
            let held = current
                .map(|stack| stack.quantity + stack.locked)
                .unwrap_or(0);
            let reserved = self.reserved_quantity(&item_def_id, None);
            if held + reserved + quantity > cap {
                return Err(format!("stack {item_def_id} exceeds cap {cap}"));
            }
            if current.is_none()
                && self.stacks.len() + self.reserved_new_stacks(None) + stacks.len()
                    >= INVENTORY_SLOTS_MAX
            {
                return Err(format!("inventory is full ({INVENTORY_SLOTS_MAX})"));
            }
            stacks.push(StackGrant {
                item_def_id,
                quantity,
                stack_cap: cap,
            });
        }
        let mut instances = Vec::new();
        for line in &input.instances {
            let instance_id = require_id("instance_id", &line.instance_id)?;
            let item_def_id = require_id("item_def_id", &line.item_def_id)?;
            if self.instances.contains_key(&instance_id)
                || instances
                    .iter()
                    .any(|held: &ItemInstance| held.instance_id == instance_id)
            {
                return Err(format!("instance {instance_id} already exists"));
            }
            if self.instances.len() + self.reserved_instances(None) + instances.len()
                >= INVENTORY_SLOTS_MAX
            {
                return Err(format!("inventory is full ({INVENTORY_SLOTS_MAX})"));
            }
            let attributes_json = if line.attributes_json.trim().is_empty() {
                "{}".into()
            } else {
                serde_json::from_str::<serde_json::Value>(&line.attributes_json)
                    .map_err(|_| "attributes_json must be a JSON object".to_string())?;
                line.attributes_json.clone()
            };
            instances.push(ItemInstance {
                instance_id,
                item_def_id,
                durability: line.durability,
                attributes_json,
                soulbound: line.soulbound,
                lock_id: String::new(),
                equipped_slot: String::new(),
            });
        }
        Ok(GrantedItems { stacks, instances })
    }

    fn plan_consume(&self, input: &ConsumeItemInput) -> Result<ConsumedItems, String> {
        if input.stacks.is_empty() && input.instance_ids.is_empty() {
            return Err("consume must include at least one item".into());
        }
        let mut stacks = Vec::new();
        for line in &input.stacks {
            let item_def_id = require_id("item_def_id", &line.item_def_id)?;
            let quantity = require_quantity(line.quantity)?;
            let available = self.stack_quantity(&item_def_id);
            if available < quantity {
                return Err(format!("not enough {item_def_id}"));
            }
            stacks.push(StackConsume {
                item_def_id,
                quantity,
            });
        }
        let mut instances = Vec::new();
        for instance_id in &input.instance_ids {
            let instance_id = require_id("instance_id", instance_id)?;
            let instance = self
                .instances
                .get(&instance_id)
                .ok_or_else(|| format!("unknown instance {instance_id}"))?;
            if !instance.lock_id.is_empty() {
                return Err("instance is locked".into());
            }
            if !instance.equipped_slot.is_empty() {
                return Err("unequip the instance before consuming it".into());
            }
            instances.push(instance_id);
        }
        Ok(ConsumedItems { stacks, instances })
    }

    fn plan_lock(&self, input: &LockItemInput) -> Result<InventoryLock, String> {
        if input.stacks.is_empty() && input.instance_ids.is_empty() {
            return Ok(InventoryLock {
                lock_id: require_op_id("lock_id", &input.lock_id)?,
                stacks: BTreeMap::new(),
                instances: Vec::new(),
            });
        }
        let lock_id = require_op_id("lock_id", &input.lock_id)?;
        let mut stacks = BTreeMap::new();
        for line in &input.stacks {
            let item_def_id = require_id("item_def_id", &line.item_def_id)?;
            let quantity = require_quantity(line.quantity)?;
            if self.stack_quantity(&item_def_id) < quantity {
                return Err(format!("not enough {item_def_id} to lock"));
            }
            *stacks.entry(item_def_id).or_insert(0) += quantity;
        }
        let mut instances = Vec::new();
        for instance_id in &input.instance_ids {
            let instance_id = require_id("instance_id", instance_id)?;
            let instance = self
                .instances
                .get(&instance_id)
                .ok_or_else(|| format!("unknown instance {instance_id}"))?;
            if instance.soulbound {
                return Err("soulbound items cannot be locked".into());
            }
            if !instance.lock_id.is_empty() {
                return Err("instance is locked".into());
            }
            if !instance.equipped_slot.is_empty() {
                return Err("unequip the instance before locking it".into());
            }
            instances.push(instance_id);
        }
        instances.sort();
        Ok(InventoryLock {
            lock_id,
            stacks,
            instances,
        })
    }

    fn preview_craft(
        &self,
        consumed: &ConsumedItems,
        granted: &GrantedItems,
    ) -> Result<(), String> {
        let mut clone = self.clone();
        clone.apply_consume(consumed);
        for line in &granted.stacks {
            let current = clone.stacks.get(&line.item_def_id);
            let cap = current
                .map(|stack| stack.stack_cap)
                .unwrap_or(line.stack_cap);
            let held = current
                .map(|stack| stack.quantity + stack.locked)
                .unwrap_or(0);
            if held + line.quantity > cap {
                return Err(format!("stack {} exceeds cap {cap}", line.item_def_id));
            }
        }
        Ok(())
    }

    fn apply_grant(&mut self, granted: &GrantedItems) {
        for line in &granted.stacks {
            let stack = self
                .stacks
                .entry(line.item_def_id.clone())
                .or_insert_with(|| ItemStack {
                    item_def_id: line.item_def_id.clone(),
                    quantity: 0,
                    locked: 0,
                    stack_cap: line.stack_cap,
                });
            stack.quantity += line.quantity;
            if stack.stack_cap == 0 {
                stack.stack_cap = line.stack_cap;
            }
        }
        for instance in &granted.instances {
            self.instances
                .insert(instance.instance_id.clone(), instance.clone());
        }
    }

    fn apply_consume(&mut self, consumed: &ConsumedItems) {
        for line in &consumed.stacks {
            if let Some(stack) = self.stacks.get_mut(&line.item_def_id) {
                stack.quantity = stack.quantity.saturating_sub(line.quantity);
                if stack.quantity == 0 && stack.locked == 0 {
                    self.stacks.remove(&line.item_def_id);
                }
            }
        }
        for instance_id in &consumed.instances {
            self.instances.remove(instance_id);
        }
    }

    fn release_lock(&mut self, lock_id: &str) {
        let Some(lock) = self.locks.remove(lock_id) else {
            return;
        };
        for (item_def_id, quantity) in lock.stacks {
            if let Some(stack) = self.stacks.get_mut(&item_def_id) {
                stack.locked = stack.locked.saturating_sub(quantity);
                stack.quantity += quantity;
            }
        }
        for instance_id in lock.instances {
            if let Some(instance) = self.instances.get_mut(&instance_id) {
                instance.lock_id.clear();
            }
        }
    }
}

/// Stackable grant/consume line.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct StackLineInput {
    /// Item definition.
    pub item_def_id: String,
    /// Quantity.
    pub quantity: u32,
    /// Stack cap (grant only; ignored on consume).
    pub stack_cap: u32,
}

/// Unique instance grant line.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct InstanceGrantInput {
    /// Instance id.
    pub instance_id: String,
    /// Item definition.
    pub item_def_id: String,
    /// Durability.
    pub durability: u32,
    /// Attributes JSON object.
    pub attributes_json: String,
    /// Soulbound flag.
    pub soulbound: bool,
}

/// [`GRANT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct GrantItemInput {
    /// Inventory owner (the cell shard).
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Stackable grants.
    pub stacks: Vec<StackLineInput>,
    /// Unique grants.
    pub instances: Vec<InstanceGrantInput>,
}

/// [`CONSUME`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ConsumeItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Stackable consumes.
    pub stacks: Vec<StackLineInput>,
    /// Unique instances to consume.
    pub instance_ids: Vec<String>,
}

/// [`LOCK`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LockItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Escrow lock id.
    pub lock_id: String,
    /// Stackable locks.
    pub stacks: Vec<StackLineInput>,
    /// Unique instances to lock.
    pub instance_ids: Vec<String>,
}

/// [`UNLOCK`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct UnlockItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Escrow lock id.
    pub lock_id: String,
}

/// [`EQUIP`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct EquipItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Unique instance.
    pub instance_id: String,
    /// Equipment slot.
    pub slot: String,
}

/// [`UNEQUIP`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct UnequipItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Equipment slot.
    pub slot: String,
}

/// [`CRAFT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CraftItemInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Ingredient stacks.
    pub ingredients: Vec<StackLineInput>,
    /// Ingredient unique instances.
    pub ingredient_instance_ids: Vec<String>,
    /// Output stacks.
    pub output_stacks: Vec<StackLineInput>,
    /// Output unique instances.
    pub output_instances: Vec<InstanceGrantInput>,
}

/// [`DELIVER_LOCKED`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct DeliverLockedInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Escrow lock id.
    pub lock_id: String,
}

/// Delivery receipt carrying the authoritative escrowed items.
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
pub struct DeliverLockedReceipt {
    /// Inventory owner.
    pub player_id: String,
    /// [`GrantedItems`] JSON of the delivered stacks and unique instances.
    pub delivered_json: String,
}

/// Prepare a settlement transfer (transport).
pub const PREPARE_TRANSFER: &str = "inventory.prepare_transfer";
/// Commit a settlement transfer (transport).
pub const COMMIT_TRANSFER: &str = "inventory.commit_transfer";
/// Abort a settlement transfer (transport).
pub const ABORT_TRANSFER: &str = "inventory.abort_transfer";
/// Deliver committed outgoing escrow (transport).
pub const FINALIZE_OUTGOING: &str = "inventory.finalize_outgoing";
/// Grant committed incoming items (transport).
pub const FINALIZE_INCOMING: &str = "inventory.finalize_incoming";
/// Reserve incoming capacity (transport).
pub const RESERVE_INCOMING: &str = "inventory.reserve_incoming";
/// Commit and finalize a transfer after the session decision (transport).
pub const RECOVER_TRANSFER: &str = "inventory.recover_transfer";

/// Transport input for inventory settlement steps.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct InventoryTransferInput {
    /// Inventory owner.
    pub player_id: String,
    /// Idempotency id.
    pub op_id: String,
    /// Transfer id.
    pub transfer_id: String,
    /// Outgoing stacks to lock.
    pub stacks: Vec<StackLineInput>,
    /// Outgoing unique instances to lock.
    pub instance_ids: Vec<String>,
    /// Incoming [`GrantedItems`] JSON reserved for this transfer.
    pub incoming_json: String,
}

/// Prepare reply: authoritative outgoing items.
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
pub struct InventoryTransferReceipt {
    /// Owner.
    pub player_id: String,
    /// Transfer id.
    pub transfer_id: String,
    /// Outgoing [`GrantedItems`] JSON.
    pub outgoing_json: String,
}

async fn handle_inventory_transfer(
    ctx: &CausalCommandContext<'_, Inventory>,
    input: InventoryTransferInput,
) -> Result<PreparedCommand<Succeeded<InventoryTransferReceipt>>, HandlerError> {
    let reply = SagaReply::from_session(ctx.session()).map_err(rejected)?;
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let mut inventory = match ctx.get(&player_id).await? {
        Some(inventory) => inventory,
        None => ctx.repo().create(),
    };
    let command = ctx.command_name();
    let outcome = apply_inventory_transfer(&mut inventory, command, &input);
    let receipt = InventoryTransferReceipt {
        player_id: player_id.clone(),
        transfer_id: input.transfer_id.clone(),
        outgoing_json: inventory
            .transfer(&input.transfer_id)
            .map(|transfer| {
                serde_json::to_string(&transfer.outgoing).unwrap_or_else(|_| "{}".into())
            })
            .unwrap_or_else(|| "{}".into()),
    };
    let reply = match &outcome {
        Ok(()) => reply.succeeded_json(&receipt),
        Err(reason) => reply.failed(reason.clone()),
    }
    .map_err(rejected)?;
    ctx.publish_events()
        .outbox(reply)
        .commit(inventory)?
        .succeeded(receipt)
}

fn apply_inventory_transfer(
    inventory: &mut Inventory,
    command: &str,
    input: &InventoryTransferInput,
) -> Result<(), String> {
    match command {
        PREPARE_TRANSFER => {
            let incoming = if input.incoming_json.trim().is_empty() {
                GrantedItems::default()
            } else {
                serde_json::from_str(&input.incoming_json)
                    .map_err(|_| "incoming_json must be GrantedItems".to_string())?
            };
            inventory.prepare_transfer(
                &input.player_id,
                &input.op_id,
                &input.transfer_id,
                &LockItemInput {
                    player_id: input.player_id.clone(),
                    op_id: input.op_id.clone(),
                    lock_id: input.transfer_id.clone(),
                    stacks: input.stacks.clone(),
                    instance_ids: input.instance_ids.clone(),
                },
                &incoming,
            )?;
            Ok(())
        }
        COMMIT_TRANSFER => {
            inventory.commit_transfer(&input.player_id, &input.op_id, &input.transfer_id)
        }
        ABORT_TRANSFER => {
            inventory.abort_transfer(&input.player_id, &input.op_id, &input.transfer_id)
        }
        FINALIZE_OUTGOING => {
            inventory.finalize_outgoing(&input.player_id, &input.op_id, &input.transfer_id)?;
            Ok(())
        }
        FINALIZE_INCOMING => {
            inventory.finalize_incoming(&input.player_id, &input.op_id, &input.transfer_id)
        }
        RESERVE_INCOMING => {
            let incoming = if input.incoming_json.trim().is_empty() {
                GrantedItems::default()
            } else {
                serde_json::from_str(&input.incoming_json)
                    .map_err(|_| "incoming_json must be GrantedItems".to_string())?
            };
            inventory.reserve_incoming(
                &input.player_id,
                &input.op_id,
                &input.transfer_id,
                &incoming,
            )
        }
        RECOVER_TRANSFER => {
            inventory.recover_transfer(&input.player_id, &input.op_id, &input.transfer_id)
        }
        other => Err(format!("unknown inventory transfer command {other}")),
    }
}

macro_rules! inventory_transfer_command {
    ($name:ident, $command:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Inventory> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<
                        InventoryTransferInput,
                        Succeeded<InventoryTransferReceipt>,
                    >($command))
                    .roles([TRANSPORT_ROLE])
                    .shard_by(|input: &InventoryTransferInput| input.player_id.clone())
                    .handle(handle_inventory_transfer)
            }
        }
    };
}

inventory_transfer_command!(PrepareTransfer, PREPARE_TRANSFER);
inventory_transfer_command!(CommitInventoryTransfer, COMMIT_TRANSFER);
inventory_transfer_command!(AbortInventoryTransfer, ABORT_TRANSFER);
inventory_transfer_command!(FinalizeOutgoing, FINALIZE_OUTGOING);
inventory_transfer_command!(FinalizeIncoming, FINALIZE_INCOMING);
inventory_transfer_command!(ReserveIncoming, RESERVE_INCOMING);
inventory_transfer_command!(RecoverInventoryTransfer, RECOVER_TRANSFER);

/// Install every inventory command on service routes.
pub fn install_inventory<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Inventory> + Send + Sync + 'static,
{
    routes
        .mount(Grant)
        .mount(Consume)
        .mount(Lock)
        .mount(Unlock)
        .mount(Equip)
        .mount(Unequip)
        .mount(Craft)
        .mount(DeliverLocked)
        .mount(PrepareTransfer)
        .mount(CommitInventoryTransfer)
        .mount(AbortInventoryTransfer)
        .mount(FinalizeOutgoing)
        .mount(FinalizeIncoming)
        .mount(ReserveIncoming)
        .mount(RecoverInventoryTransfer)
}

/// Mount every inventory command.
pub fn mount_inventory(cell: AggregateCell<Inventory>) -> AggregateCell<Inventory> {
    cell.mount(Grant)
        .mount(Consume)
        .mount(Lock)
        .mount(Unlock)
        .mount(Equip)
        .mount(Unequip)
        .mount(Craft)
        .mount(DeliverLocked)
        .mount(PrepareTransfer)
        .mount(CommitInventoryTransfer)
        .mount(AbortInventoryTransfer)
        .mount(FinalizeOutgoing)
        .mount(FinalizeIncoming)
        .mount(ReserveIncoming)
        .mount(RecoverInventoryTransfer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant_stack(inventory: &mut Inventory, op_id: &str, item: &str, qty: u32, cap: u32) {
        inventory
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: op_id.into(),
                    stacks: vec![StackLineInput {
                        item_def_id: item.into(),
                        quantity: qty,
                        stack_cap: cap,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
    }

    #[test]
    fn grant_and_consume_stackable_items_respect_caps_and_idempotency() {
        let mut inventory = Inventory::default();
        grant_stack(&mut inventory, "g1", "potion", 5, 10);
        grant_stack(&mut inventory, "g1", "potion", 5, 10);
        assert_eq!(inventory.stack_quantity("potion"), 5);
        let over = inventory.grant(
            "admin",
            GrantItemInput {
                player_id: "p1".into(),
                op_id: "g2".into(),
                stacks: vec![StackLineInput {
                    item_def_id: "potion".into(),
                    quantity: 6,
                    stack_cap: 10,
                }],
                instances: vec![],
            },
        );
        assert!(over.unwrap_err().contains("exceeds cap"));
        inventory
            .consume(
                "p1",
                ConsumeItemInput {
                    player_id: "p1".into(),
                    op_id: "c1".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 2,
                        stack_cap: 0,
                    }],
                    instance_ids: vec![],
                },
            )
            .unwrap();
        inventory
            .consume(
                "p1",
                ConsumeItemInput {
                    player_id: "p1".into(),
                    op_id: "c1".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 2,
                        stack_cap: 0,
                    }],
                    instance_ids: vec![],
                },
            )
            .unwrap();
        assert_eq!(inventory.stack_quantity("potion"), 3);
    }

    #[test]
    fn unique_instances_equip_lock_and_soulbound_rules() {
        let mut inventory = Inventory::default();
        inventory
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: "g-sword".into(),
                    stacks: vec![],
                    instances: vec![InstanceGrantInput {
                        instance_id: "sword-1".into(),
                        item_def_id: "sword".into(),
                        durability: 40,
                        attributes_json: "{\"plus\":1}".into(),
                        soulbound: false,
                    }],
                },
            )
            .unwrap();
        inventory
            .grant(
                "admin",
                GrantItemInput {
                    player_id: "p1".into(),
                    op_id: "g-ring".into(),
                    stacks: vec![],
                    instances: vec![InstanceGrantInput {
                        instance_id: "ring-1".into(),
                        item_def_id: "ring".into(),
                        durability: 10,
                        attributes_json: String::new(),
                        soulbound: true,
                    }],
                },
            )
            .unwrap();
        inventory
            .equip(
                "p1",
                EquipItemInput {
                    player_id: "p1".into(),
                    op_id: "eq1".into(),
                    instance_id: "sword-1".into(),
                    slot: "mainhand".into(),
                },
            )
            .unwrap();
        let locked_equipped = inventory.lock(
            "p1",
            LockItemInput {
                player_id: "p1".into(),
                op_id: "lk1".into(),
                lock_id: "trade-1".into(),
                stacks: vec![],
                instance_ids: vec!["sword-1".into()],
            },
        );
        assert!(locked_equipped.unwrap_err().contains("unequip"));
        inventory
            .unequip(
                "p1",
                UnequipItemInput {
                    player_id: "p1".into(),
                    op_id: "uq1".into(),
                    slot: "mainhand".into(),
                },
            )
            .unwrap();
        inventory
            .lock(
                "p1",
                LockItemInput {
                    player_id: "p1".into(),
                    op_id: "lk2".into(),
                    lock_id: "trade-1".into(),
                    stacks: vec![],
                    instance_ids: vec!["sword-1".into()],
                },
            )
            .unwrap();
        let soulbound = inventory.lock(
            "p1",
            LockItemInput {
                player_id: "p1".into(),
                op_id: "lk3".into(),
                lock_id: "trade-2".into(),
                stacks: vec![],
                instance_ids: vec!["ring-1".into()],
            },
        );
        assert!(soulbound.unwrap_err().contains("soulbound"));
        inventory
            .unlock(
                "p1",
                UnlockItemInput {
                    player_id: "p1".into(),
                    op_id: "ul1".into(),
                    lock_id: "trade-1".into(),
                },
            )
            .unwrap();
        assert!(inventory.instance("sword-1").unwrap().lock_id.is_empty());
        let late = inventory.lock(
            "p1",
            LockItemInput {
                player_id: "p1".into(),
                op_id: "lk4".into(),
                lock_id: "trade-1".into(),
                stacks: vec![],
                instance_ids: vec!["sword-1".into()],
            },
        );
        assert!(late.unwrap_err().contains("cancelled"));
    }

    #[test]
    fn craft_is_atomic_and_idempotent() {
        let mut inventory = Inventory::default();
        grant_stack(&mut inventory, "g-ore", "ore", 3, 20);
        inventory
            .craft(
                "p1",
                CraftItemInput {
                    player_id: "p1".into(),
                    op_id: "craft-1".into(),
                    ingredients: vec![StackLineInput {
                        item_def_id: "ore".into(),
                        quantity: 2,
                        stack_cap: 0,
                    }],
                    ingredient_instance_ids: vec![],
                    output_stacks: vec![StackLineInput {
                        item_def_id: "ingot".into(),
                        quantity: 1,
                        stack_cap: 20,
                    }],
                    output_instances: vec![],
                },
            )
            .unwrap();
        inventory
            .craft(
                "p1",
                CraftItemInput {
                    player_id: "p1".into(),
                    op_id: "craft-1".into(),
                    ingredients: vec![StackLineInput {
                        item_def_id: "ore".into(),
                        quantity: 2,
                        stack_cap: 0,
                    }],
                    ingredient_instance_ids: vec![],
                    output_stacks: vec![StackLineInput {
                        item_def_id: "ingot".into(),
                        quantity: 1,
                        stack_cap: 20,
                    }],
                    output_instances: vec![],
                },
            )
            .unwrap();
        assert_eq!(inventory.stack_quantity("ore"), 1);
        assert_eq!(inventory.stack_quantity("ingot"), 1);
        let missing = inventory.craft(
            "p1",
            CraftItemInput {
                player_id: "p1".into(),
                op_id: "craft-2".into(),
                ingredients: vec![StackLineInput {
                    item_def_id: "ore".into(),
                    quantity: 5,
                    stack_cap: 0,
                }],
                ingredient_instance_ids: vec![],
                output_stacks: vec![StackLineInput {
                    item_def_id: "ingot".into(),
                    quantity: 1,
                    stack_cap: 20,
                }],
                output_instances: vec![],
            },
        );
        assert!(missing.is_err());
        assert_eq!(inventory.stack_quantity("ore"), 1);
        assert_eq!(inventory.stack_quantity("ingot"), 1);
    }

    #[test]
    fn locked_stack_quantity_cannot_be_consumed() {
        let mut inventory = Inventory::default();
        grant_stack(&mut inventory, "g1", "potion", 4, 10);
        inventory
            .lock(
                "p1",
                LockItemInput {
                    player_id: "p1".into(),
                    op_id: "lk".into(),
                    lock_id: "auc-1".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 3,
                        stack_cap: 0,
                    }],
                    instance_ids: vec![],
                },
            )
            .unwrap();
        assert_eq!(inventory.stack_quantity("potion"), 1);
        assert_eq!(inventory.stack_locked("potion"), 3);
        let other_player = inventory.lock(
            "p2",
            LockItemInput {
                player_id: "p1".into(),
                op_id: "lk-other".into(),
                lock_id: "stolen".into(),
                stacks: vec![StackLineInput {
                    item_def_id: "potion".into(),
                    quantity: 1,
                    stack_cap: 0,
                }],
                instance_ids: vec![],
            },
        );
        assert!(other_player.unwrap_err().contains("not your inventory"));
        let consume = inventory.consume(
            "p1",
            ConsumeItemInput {
                player_id: "p1".into(),
                op_id: "c1".into(),
                stacks: vec![StackLineInput {
                    item_def_id: "potion".into(),
                    quantity: 2,
                    stack_cap: 0,
                }],
                instance_ids: vec![],
            },
        );
        assert!(consume.is_err());
    }

    #[test]
    fn delivery_retries_are_keyed_to_the_lock_that_consumed_the_escrow() {
        let mut inventory = Inventory::default();
        grant_stack(&mut inventory, "g1", "potion", 4, 10);
        grant_stack(&mut inventory, "g2", "rag", 2, 10);
        inventory
            .lock(
                "p1",
                LockItemInput {
                    player_id: "p1".into(),
                    op_id: "lk-a".into(),
                    lock_id: "trade-a".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "potion".into(),
                        quantity: 2,
                        stack_cap: 0,
                    }],
                    instance_ids: vec![],
                },
            )
            .unwrap();
        inventory
            .lock(
                "p1",
                LockItemInput {
                    player_id: "p1".into(),
                    op_id: "lk-b".into(),
                    lock_id: "trade-b".into(),
                    stacks: vec![StackLineInput {
                        item_def_id: "rag".into(),
                        quantity: 1,
                        stack_cap: 0,
                    }],
                    instance_ids: vec![],
                },
            )
            .unwrap();
        let first = inventory
            .deliver_locked(
                "admin",
                DeliverLockedInput {
                    player_id: "p1".into(),
                    op_id: "del-a".into(),
                    lock_id: "trade-a".into(),
                },
            )
            .unwrap();
        inventory
            .deliver_locked(
                "admin",
                DeliverLockedInput {
                    player_id: "p1".into(),
                    op_id: "del-b".into(),
                    lock_id: "trade-b".into(),
                },
            )
            .unwrap();
        let retry = inventory
            .deliver_locked(
                "admin",
                DeliverLockedInput {
                    player_id: "p1".into(),
                    op_id: "del-a-retry".into(),
                    lock_id: "trade-a".into(),
                },
            )
            .unwrap();
        assert_eq!(retry.delivered_json, first.delivered_json);
        assert!(retry.delivered_json.contains("potion"));
        assert!(!retry.delivered_json.contains("rag"));
        let missing = inventory.deliver_locked(
            "admin",
            DeliverLockedInput {
                player_id: "p1".into(),
                op_id: "del-missing".into(),
                lock_id: "no-such-lock".into(),
            },
        );
        assert_eq!(missing.unwrap_err(), "unknown lock");
    }
}
