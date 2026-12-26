//! Vesper v1. Two small, independent words describe a player. Each field
//! is a choice, never an arbitrary model path, material, grant or stat.
//! Keep indices stable. A game decides how ranks are earned and stored.
//! No runtime, renderer, user identity or asset dependencies.

use serde::Serialize;

pub mod condition;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Field {
    pub key: &'static str,
    pub shift: u8,
    pub mask: u32,
    /// Optional high bit outside the original contiguous field. Existing
    /// character records keep their indices and their exact wire format.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<u8>,
    /// Rank needed per choice. Appearance choices are always free.
    pub ranks: &'static [u8],
}

impl Field {
    const fn new(key: &'static str, shift: u8, mask: u32, ranks: &'static [u8]) -> Self {
        Self {
            key,
            shift,
            mask,
            high: None,
            ranks,
        }
    }

    pub const fn read(self, word: u32) -> u32 {
        let low = (word >> self.shift) & self.mask;
        match self.high {
            Some(bit) => low + ((word >> bit) & 1) * (self.mask + 1),
            None => low,
        }
    }

    const fn bits(self) -> u32 {
        let low = self.mask << self.shift;
        match self.high {
            Some(bit) => low | (1 << bit),
            None => low,
        }
    }

    pub const fn set(self, word: u32, choice: u32) -> u32 {
        assert!(choice <= self.read(u32::MAX));
        let low = (word & !self.bits()) | ((choice & self.mask) << self.shift);
        match self.high {
            Some(bit) if choice > self.mask => low | (1 << bit),
            _ => low,
        }
    }
}

pub const FRAME: Field = Field::new("frame", 0, 1, &[]);
pub const HAIR: Field = Field {
    high: Some(31),
    ..Field::new("hair", 1, 3, &[0; 6])
};
pub const BEARD: Field = Field::new("beard", 3, 1, &[]);
pub const SKIN: Field = Field::new("skin", 4, 7, &[]);
pub const HAIR_COLOR: Field = Field::new("hairColor", 7, 7, &[]);
pub const EYES: Field = Field::new("eyes", 10, 7, &[]);
pub const HEIGHT: Field = Field::new("height", 13, 7, &[]);
pub const BUILD: Field = Field::new("build", 16, 7, &[]);
pub const DYE: Field = Field::new("dye", 19, 7, &[]);
pub const FACE: Field = Field::new("face", 22, 7, &[]);
pub const TRIM: Field = Field::new("trim", 25, 7, &[]);
pub const NOSE: Field = Field::new("nose", 28, 7, &[]);
pub const FEATURES: &[Field] = &[
    FRAME, HAIR, BEARD, SKIN, HAIR_COLOR, EYES, HEIGHT, BUILD, DYE, FACE, TRIM, NOSE,
];

/// Zero always leaves safe base coverage. The ordinary and enchanted
/// versions share a slot, so a covered item keeps its grant until replaced.
pub const BASE: Field = Field::new("base", 0, 1, &[0, 3]);
pub const SHIRT: Field = Field::new("shirt", 1, 1, &[0, 0]);
pub const LEGS: Field = Field::new("legs", 2, 3, &[0, 0, 0]);
pub const FEET: Field = Field::new("feet", 4, 3, &[0, 0, 5]);
pub const COAT: Field = Field::new("coat", 6, 1, &[0, 4]);
pub const SHOULDERS: Field = Field::new("shoulders", 7, 1, &[0, 5]);
pub const NECK: Field = Field::new("neck", 8, 1, &[0, 4]);
pub const WAIST: Field = Field::new("waist", 9, 1, &[0, 4]);
pub const ARMS: Field = Field::new("arms", 10, 1, &[0, 5]);
pub const SWORD: Field = Field::new("sword", 11, 1, &[0, 1]);
pub const SHIELD: Field = Field::new("shield", 12, 1, &[0, 2]);
pub const SLOTS: &[Field] = &[
    SWORD, SHIELD, BASE, SHIRT, LEGS, FEET, COAT, NECK, WAIST, SHOULDERS, ARMS,
];

pub const EVERYDAY: u16 = FEET.set(LEGS.set(SHIRT.set(0, 1), 2), 1) as u16;
pub const MAX_RANK: u8 = 5;

/// Match the original Kael and Lyra presets. Names only seed an unsaved
/// character. Once saved, even changing the display name keeps the look.
pub fn starter(name: &str) -> u32 {
    let hash = name.encode_utf16().fold(2166136261u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(16777619)
    });
    let frame = hash & 1;
    let mut look = 0;
    for (field, value) in [
        (FRAME, frame),
        (HAIR, frame),
        (BEARD, 1 - frame),
        (SKIN, 3 - frame),
        (HAIR_COLOR, 1),
        (EYES, 3),
        (HEIGHT, 3),
        (BUILD, 3),
        (FACE, 3),
        (NOSE, 3),
    ] {
        look = field.set(look, value);
    }
    look
}

/// Everything that has to be owned before it is worn: each choice with a
/// rank, in an order that never changes. A set of owned items is a mask
/// over this list.
pub const ITEMS: &[(Field, u32)] = &[
    (SWORD, 1),
    (SHIELD, 1),
    (BASE, 1),
    (COAT, 1),
    (NECK, 1),
    (WAIST, 1),
    (SHOULDERS, 1),
    (ARMS, 1),
    (FEET, 2),
];

/// The rank that unlocks item `item` of [`ITEMS`], which is also how rare it is.
pub fn item_rank(item: usize) -> u8 {
    let (slot, choice) = ITEMS[item];
    slot.ranks[choice as usize]
}

/// The items a rank unlocks.
pub fn earned(rank: u8) -> u16 {
    (0..ITEMS.len())
        .filter(|&item| item_rank(item) <= rank)
        .fold(0, |mask, item| mask | 1 << item)
}

/// `gear` with item `item` put on.
pub fn wearing(gear: u16, item: usize) -> u16 {
    let (slot, choice) = ITEMS[item];
    slot.set(gear.into(), choice) as u16
}

/// Bounds-check every choice, including reserved bits, before committing,
/// applying a receipt or accepting a handoff. A choice with a rank must be
/// among the `owned` items, however they were come by.
pub fn allowed(look: u32, gear: u16, owned: u16) -> bool {
    let within = |fields: &[Field], word: u32| {
        let mut remaining = word;
        for field in fields {
            remaining &= !field.bits();
            let choice = field.read(word);
            let free = match field.ranks.get(choice as usize) {
                _ if field.ranks.is_empty() => true,
                Some(0) => true,
                Some(_) => ITEMS
                    .iter()
                    .position(|&(slot, c)| slot.key == field.key && c == choice)
                    .is_some_and(|item| owned >> item & 1 == 1),
                None => false,
            };
            if !free {
                return false;
            }
        }
        remaining == 0
    };
    within(FEATURES, look) && within(SLOTS, gear.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kit(pub u16);

impl Kit {
    pub const fn get(self, slot: Field) -> u32 {
        slot.read(self.0 as u32)
    }

    pub const fn has(self, slot: Field) -> bool {
        self.get(slot) != 0
    }

    pub const fn flight(self) -> bool {
        self.has(BASE)
    }

    /// Each piece of steel absorbs one point from a monster hit. The
    /// shield intercepts a frontal block. Rear hits still count.
    pub fn received(self, damage: i32, blocked: bool) -> i32 {
        if damage <= 0 || (blocked && self.has(SHIELD)) {
            return 0;
        }
        let steel = i32::from(self.has(SHOULDERS))
            + i32::from(self.has(ARMS))
            + i32::from(self.get(FEET) == 2);
        (damage - steel).max(1)
    }

    pub fn strike(self, damage: i32) -> i32 {
        damage + if self.has(SWORD) { 5 } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_disjoint_and_round_trip() {
        for fields in [FEATURES, SLOTS] {
            let mut used = 0;
            for field in fields {
                let bits = field.bits();
                assert_eq!(used & bits, 0, "{}", field.key);
                used |= bits;
                for value in 0..=field.read(u32::MAX) {
                    let word = field.set(u32::MAX, value);
                    assert_eq!(field.read(word), value);
                    assert_eq!(word | bits, u32::MAX);
                }
            }
        }
        assert_eq!(FRAME.read(starter("Lyra")), 1);
        assert_eq!(FRAME.read(starter("Kael")), 0);
        assert!(allowed(starter("🌍"), EVERYDAY, 0));
    }

    #[test]
    fn the_items_are_exactly_the_choices_with_a_rank() {
        let mut ranked = 0;
        for slot in SLOTS {
            for (choice, &rank) in slot.ranks.iter().enumerate() {
                let listed = ITEMS
                    .iter()
                    .filter(|&&(s, c)| s.key == slot.key && c as usize == choice)
                    .count();
                assert_eq!(listed, usize::from(rank > 0), "{} {choice}", slot.key);
                ranked += usize::from(rank > 0);
            }
        }
        assert_eq!(ranked, ITEMS.len());
        assert!(ITEMS.len() <= 16);
        assert_eq!(earned(0), 0);
        assert_eq!(earned(MAX_RANK), (1 << ITEMS.len()) - 1);
        // One looted item is wearable without any rank, and nothing else is.
        for item in 0..ITEMS.len() {
            let gear = wearing(EVERYDAY, item);
            assert!(allowed(0, gear, 1 << item));
            assert!(!allowed(0, gear, !(1 << item)));
            assert!(allowed(0, gear, earned(item_rank(item))));
        }
    }

    #[test]
    fn every_wire_value_obeys_the_rank_table() {
        let mut counts = [0; 6];
        for bits in 0..=u16::MAX {
            let mut could = false;
            for rank in 0..=MAX_RANK {
                let can_wear = allowed(0, bits, earned(rank));
                assert!(!could || can_wear);
                if can_wear {
                    counts[rank as usize] += 1;
                }
                could = can_wear;
            }
        }
        assert_eq!(counts, [12, 24, 48, 96, 768, 4608]);
        let old = starter("Lyra");
        for cut in 0..8 {
            let styled = HAIR.set(old, cut);
            assert_eq!(allowed(styled, EVERYDAY, 0), cut < 6);
            assert_eq!(styled >> 31, cut >> 2);
            assert_eq!(HAIR.set(styled, HAIR.read(old)), old);
        }
    }

    #[test]
    fn grants_depend_on_the_actual_slot_even_under_a_coat() {
        let basic = Kit(EVERYDAY);
        let flying = Kit(BASE.set(COAT.set(EVERYDAY.into(), 1), 1) as u16);
        assert!(!basic.flight());
        assert!(flying.flight());
        assert!(!Kit(BASE.set(flying.0.into(), 0) as u16).flight());
        let steel = Kit(SHIELD.set(ARMS.set(SHOULDERS.set(FEET.set(0, 2), 1), 1), 1) as u16);
        assert_eq!(steel.received(4, true), 0);
        assert_eq!(steel.received(12, false), 9);
        assert_eq!(basic.received(12, false), 12);
        assert_eq!(Kit(SWORD.set(0, 1) as u16).strike(10), 15);
        assert_eq!(basic.strike(10), 10);
    }
}
