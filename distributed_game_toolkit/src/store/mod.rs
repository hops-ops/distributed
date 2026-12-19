//! Versioned item catalog, time-boxed store offers, redemption codes, and
//! deterministic loot rolls.
//!
//! [`ItemCatalog`] publishes item definitions. [`StoreOffer`] is a time-boxed
//! listing with a currency price, per-player purchase limits, and an optional
//! entitlement. [`RedemptionCode`] is a promo/creator code. [`LootRoll`]
//! records the explicit seed so a weighted roll is reproducible.

#![allow(missing_docs)]

pub mod catalog;
pub mod code;
pub mod loot;
pub mod offer;

pub use catalog::{
    mount_item_catalog, ItemCatalog, ItemCatalogState, ItemDef, ItemDefInput, LootTableInput,
    PublishCatalogInput, ITEM_CATALOG, PUBLISH_CATALOG,
};
pub use code::{
    mount_redemption_code, ClaimCodeInput, CreateCodeInput, RedemptionCode, RedemptionCodeState,
    CLAIM_CODE, CREATE_CODE, REDEMPTION_CODE,
};
pub use loot::{
    mount_loot_roll, roll_loot, splitmix64, LootEntry, LootEntryInput, LootRoll, LootRollResult,
    LootRollState, RollLootInput, LOOT_ROLL, ROLL_LOOT,
};
pub use offer::{
    mount_store_offer, CreateOfferInput, PurchaseOfferInput, StoreOffer, StoreOfferState,
    CREATE_OFFER, PURCHASE, STORE_OFFER,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_publish_increments_version() {
        let mut catalog = ItemCatalog::default();
        catalog
            .publish(
                "admin",
                PublishCatalogInput {
                    catalog_id: "main".into(),
                    items: vec![ItemDefInput {
                        item_def_id: "potion".into(),
                        stackable: true,
                        stack_cap: 20,
                        soulbound: false,
                    }],
                    loot_tables: vec![],
                },
            )
            .unwrap();
        assert_eq!(catalog.state().version, 1);
        catalog
            .publish(
                "admin",
                PublishCatalogInput {
                    catalog_id: "main".into(),
                    items: vec![ItemDefInput {
                        item_def_id: "potion".into(),
                        stackable: true,
                        stack_cap: 20,
                        soulbound: false,
                    }],
                    loot_tables: vec![],
                },
            )
            .unwrap();
        assert_eq!(catalog.state().version, 1);
    }

    #[test]
    fn store_purchase_limits_window_entitlement_and_idempotency() {
        let mut offer = StoreOffer::default();
        offer
            .create_offer(
                "admin",
                CreateOfferInput {
                    offer_id: "starter".into(),
                    item_def_id: "potion".into(),
                    quantity: 1,
                    currency: "gold".into(),
                    price: 5,
                    starts_at_ms: 100,
                    ends_at_ms: 200,
                    purchase_limit: 1,
                    entitlement: "founder".into(),
                },
            )
            .unwrap();
        let early = offer.purchase_at(
            "p1",
            PurchaseOfferInput {
                offer_id: "starter".into(),
                purchase_id: "buy-1".into(),
                entitlements: vec!["founder".into()],
                now_ms: 50,
            },
            50,
        );
        assert!(early.unwrap_err().contains("not yet"));
        let missing = offer.purchase_at(
            "p1",
            PurchaseOfferInput {
                offer_id: "starter".into(),
                purchase_id: "buy-1".into(),
                entitlements: vec![],
                now_ms: 150,
            },
            150,
        );
        assert!(missing.unwrap_err().contains("entitlement"));
        offer
            .purchase_at(
                "p1",
                PurchaseOfferInput {
                    offer_id: "starter".into(),
                    purchase_id: "buy-1".into(),
                    entitlements: vec!["founder".into()],
                    now_ms: 150,
                },
                150,
            )
            .unwrap();
        offer
            .purchase_at(
                "p1",
                PurchaseOfferInput {
                    offer_id: "starter".into(),
                    purchase_id: "buy-1".into(),
                    entitlements: vec!["founder".into()],
                    now_ms: 150,
                },
                150,
            )
            .unwrap();
        assert_eq!(offer.purchases_of("p1"), 1);
        let limit = offer.purchase_at(
            "p1",
            PurchaseOfferInput {
                offer_id: "starter".into(),
                purchase_id: "buy-2".into(),
                entitlements: vec!["founder".into()],
                now_ms: 150,
            },
            150,
        );
        assert!(limit.unwrap_err().contains("limit"));
        let ended = offer.purchase_at(
            "p2",
            PurchaseOfferInput {
                offer_id: "starter".into(),
                purchase_id: "buy-3".into(),
                entitlements: vec!["founder".into()],
                now_ms: 200,
            },
            200,
        );
        assert!(ended.unwrap_err().contains("ended"));
    }

    #[test]
    fn redemption_codes_are_per_player_idempotent_and_capped() {
        let mut code = RedemptionCode::default();
        code.create(
            "admin",
            CreateCodeInput {
                code_id: "welcome".into(),
                max_uses: 2,
                expires_at_ms: 500,
                reward_item_def_id: "potion".into(),
                reward_quantity: 1,
                reward_currency: String::new(),
                reward_amount: 0,
            },
        )
        .unwrap();
        code.claim_at(
            "p1",
            ClaimCodeInput {
                code_id: "welcome".into(),
                now_ms: 10,
            },
            10,
        )
        .unwrap();
        code.claim_at(
            "p1",
            ClaimCodeInput {
                code_id: "welcome".into(),
                now_ms: 11,
            },
            11,
        )
        .unwrap();
        assert_eq!(code.state().uses, 1);
        code.claim_at(
            "p2",
            ClaimCodeInput {
                code_id: "welcome".into(),
                now_ms: 12,
            },
            12,
        )
        .unwrap();
        let capped = code.claim_at(
            "p3",
            ClaimCodeInput {
                code_id: "welcome".into(),
                now_ms: 13,
            },
            13,
        );
        assert!(capped.unwrap_err().contains("remaining"));
        let mut expired = RedemptionCode::default();
        expired
            .create(
                "admin",
                CreateCodeInput {
                    code_id: "old".into(),
                    max_uses: 1,
                    expires_at_ms: 5,
                    reward_item_def_id: String::new(),
                    reward_quantity: 0,
                    reward_currency: "gold".into(),
                    reward_amount: 10,
                },
            )
            .unwrap();
        let late = expired.claim_at(
            "p1",
            ClaimCodeInput {
                code_id: "old".into(),
                now_ms: 5,
            },
            5,
        );
        assert!(late.unwrap_err().contains("expired"));
    }

    #[test]
    fn loot_rolls_are_deterministic_for_a_seed() {
        let entries = vec![
            LootEntry {
                item_def_id: "potion".into(),
                weight: 3,
                quantity: 1,
            },
            LootEntry {
                item_def_id: "sword".into(),
                weight: 1,
                quantity: 1,
            },
        ];
        let a = roll_loot(42, &entries).unwrap();
        let b = roll_loot(42, &entries).unwrap();
        assert_eq!(a, b);
        let c = roll_loot(43, &entries).unwrap();
        // Different seeds may collide, but the function must stay pure.
        let _ = c;
        let mut roll = LootRoll::default();
        roll.roll(
            "p1",
            RollLootInput {
                roll_id: "r1".into(),
                table_id: "chest".into(),
                player_id: String::new(),
                seed: 42,
                entries: entries
                    .iter()
                    .map(|entry| LootEntryInput {
                        item_def_id: entry.item_def_id.clone(),
                        weight: entry.weight,
                        quantity: entry.quantity,
                    })
                    .collect(),
            },
        )
        .unwrap();
        let first = roll.state();
        roll.roll(
            "p1",
            RollLootInput {
                roll_id: "r1".into(),
                table_id: "chest".into(),
                player_id: String::new(),
                seed: 99,
                entries: entries
                    .iter()
                    .map(|entry| LootEntryInput {
                        item_def_id: entry.item_def_id.clone(),
                        weight: entry.weight,
                        quantity: entry.quantity,
                    })
                    .collect(),
            },
        )
        .unwrap();
        assert_eq!(roll.state(), first);
        assert_eq!(roll.state().seed, 42);
    }
}
