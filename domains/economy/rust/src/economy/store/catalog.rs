//! Versioned item catalog and loot tables.

#![allow(missing_docs)]

use std::collections::BTreeMap;

use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{CausalRouteDependencies, Routes};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::error::{require_id, require_quantity, CATALOG_ITEMS_MAX, LOOT_ENTRIES_MAX};
use crate::store::loot::{LootEntry, LootEntryInput};

/// Aggregate type (cell `ItemCatalog:{catalog_id}`).
pub const ITEM_CATALOG: &str = "ItemCatalog";

/// One catalog item definition.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDef {
    /// Definition id.
    pub item_def_id: String,
    /// Stackable when true.
    pub stackable: bool,
    /// Stack cap for stackable items.
    pub stack_cap: u32,
    /// Default soulbound flag for unique grants.
    pub soulbound: bool,
}

/// Versioned item catalog.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct ItemCatalog {
    entity: Entity,
    catalog_id: String,
    version: u32,
    items: BTreeMap<String, ItemDef>,
    loot_tables: BTreeMap<String, Vec<LootEntry>>,
}

/// Post-transition catalog: one `item_catalogs` row.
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
pub struct ItemCatalogState {
    /// Catalog id.
    pub catalog_id: String,
    /// Version.
    pub version: u32,
    /// Item count.
    pub item_count: u32,
    /// Items JSON.
    pub items_json: String,
    /// Loot tables JSON.
    pub loot_tables_json: String,
}

impl From<&ItemCatalog> for ItemCatalogState {
    fn from(catalog: &ItemCatalog) -> Self {
        Self {
            catalog_id: catalog.catalog_id.clone(),
            version: catalog.version,
            item_count: catalog.items.len() as u32,
            items_json: serde_json::to_string(&catalog.items).unwrap_or_else(|_| "{}".into()),
            loot_tables_json: serde_json::to_string(&catalog.loot_tables)
                .unwrap_or_else(|_| "{}".into()),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "ItemCatalog",
    events = "ItemCatalogEvent",
    domain_state = ItemCatalogState
)]
impl ItemCatalog {
    /// Publish a new catalog version (replaces items and loot tables).
    #[command(
        "catalog.publish",
        shard = catalog_id,
        load = or_create,
        outcome = succeeded,
        roles = ["admin"]
    )]
    pub fn publish(
        &mut self,
        #[principal] _admin: &str,
        input: PublishCatalogInput,
    ) -> Result<ItemCatalogState, String> {
        let catalog_id = require_id("catalog_id", &input.catalog_id)?;
        if input.items.len() > CATALOG_ITEMS_MAX {
            return Err(format!("at most {CATALOG_ITEMS_MAX} items"));
        }
        let mut items = BTreeMap::new();
        for item in &input.items {
            let item_def_id = require_id("item_def_id", &item.item_def_id)?;
            let stack_cap = if item.stackable {
                if item.stack_cap == 0 {
                    return Err("stack_cap must be at least 1".into());
                }
                item.stack_cap
            } else {
                1
            };
            items.insert(
                item_def_id.clone(),
                ItemDef {
                    item_def_id,
                    stackable: item.stackable,
                    stack_cap,
                    soulbound: item.soulbound,
                },
            );
        }
        let mut loot_tables = BTreeMap::new();
        for table in &input.loot_tables {
            let table_id = require_id("table_id", &table.table_id)?;
            if table.entries.len() > LOOT_ENTRIES_MAX {
                return Err(format!("at most {LOOT_ENTRIES_MAX} loot entries"));
            }
            let mut entries = Vec::new();
            for entry in &table.entries {
                entries.push(LootEntry {
                    item_def_id: require_id("item_def_id", &entry.item_def_id)?,
                    weight: entry.weight,
                    quantity: require_quantity(entry.quantity)?,
                });
            }
            loot_tables.insert(table_id, entries);
        }
        if self.catalog_id.is_empty() || self.items != items || self.loot_tables != loot_tables {
            self.published(catalog_id, self.version + 1, items, loot_tables)
                .map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    #[event("catalog.published", version = 1, domain)]
    fn published(
        &mut self,
        catalog_id: String,
        version: u32,
        items: BTreeMap<String, ItemDef>,
        loot_tables: BTreeMap<String, Vec<LootEntry>>,
    ) {
        self.entity.set_id(&catalog_id);
        self.catalog_id = catalog_id;
        self.version = version;
        self.items = items;
        self.loot_tables = loot_tables;
    }
}

impl ItemCatalog {
    /// Outward state.
    pub fn state(&self) -> ItemCatalogState {
        ItemCatalogState::from(self)
    }

    /// Lookup an item definition.
    pub fn item(&self, item_def_id: &str) -> Option<&ItemDef> {
        self.items.get(item_def_id)
    }

    /// Lookup a loot table.
    pub fn loot_table(&self, table_id: &str) -> Option<&[LootEntry]> {
        self.loot_tables.get(table_id).map(Vec::as_slice)
    }
}

/// Catalog item input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ItemDefInput {
    /// Definition id.
    pub item_def_id: String,
    /// Stackable.
    pub stackable: bool,
    /// Stack cap.
    pub stack_cap: u32,
    /// Soulbound default.
    pub soulbound: bool,
}

/// Loot table input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct LootTableInput {
    /// Table id.
    pub table_id: String,
    /// Entries.
    pub entries: Vec<LootEntryInput>,
}

/// Publish catalog input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PublishCatalogInput {
    /// Catalog id.
    pub catalog_id: String,
    /// Items.
    pub items: Vec<ItemDefInput>,
    /// Loot tables.
    pub loot_tables: Vec<LootTableInput>,
}

/// Install catalog commands on service routes.
pub fn install_item_catalog<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = ItemCatalog> + Send + Sync + 'static,
{
    routes.mount(Publish)
}

/// Mount catalog commands.
pub fn mount_item_catalog(cell: AggregateCell<ItemCatalog>) -> AggregateCell<ItemCatalog> {
    cell.mount(Publish)
}

/// Publish command name.
pub const PUBLISH_CATALOG: &str = Publish::COMMAND;
