//! Vesper v2. Three 32-bit words describe a player. Each field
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
    /// Optional first upper bit outside the original contiguous field. Existing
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
            Some(bit) => low + ((word >> bit) & self.upper_mask()) * (self.mask + 1),
            None => low,
        }
    }

    const fn extend(mut self, at: u8) -> Self {
        self.high = Some(at);
        self
    }

    const fn upper_mask(self) -> u32 {
        ((self.ranks.len() as u32).next_power_of_two() - 1) / (self.mask + 1)
    }

    const fn bits(self) -> u32 {
        let low = self.mask << self.shift;
        match self.high {
            Some(bit) => low | (self.upper_mask() << bit),
            None => low,
        }
    }

    pub const fn set(self, word: u32, choice: u32) -> u32 {
        assert!(choice <= self.read(u32::MAX));
        let low = (word & !self.bits()) | ((choice & self.mask) << self.shift);
        match self.high {
            Some(bit) => low | ((choice / (self.mask + 1)) << bit),
            _ => low,
        }
    }
}

pub const FRAME: Field = Field::new("frame", 0, 1, &[]);
pub const HAIR: Field = Field {
    high: Some(31),
    ..Field::new("hair", 1, 3, &[0; 8])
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
pub const SHIRT: Field = Field::new("shirt", 1, 1, &[0; 6]).extend(14);
pub const LEGS: Field = Field::new("legs", 2, 3, &[0; 7]).extend(16);
pub const FEET: Field = Field::new("feet", 4, 3, &[0, 0, 5, 0, 0, 0, 0, 0]).extend(17);
pub const COAT: Field = Field::new("coat", 6, 1, &[0, 4, 0, 0, 0, 0, 0]).extend(18);
pub const SHOULDERS: Field = Field::new("shoulders", 7, 1, &[0, 5, 5, 5]).extend(22);
pub const NECK: Field = Field::new("neck", 8, 1, &[0, 4, 0, 0]).extend(20);
pub const WAIST: Field = Field::new("waist", 9, 1, &[0, 4, 0, 0]).extend(21);
pub const ARMS: Field = Field::new("arms", 10, 1, &[0, 5, 5, 5]).extend(23);
pub const SWORD: Field = Field::new("sword", 11, 1, &[0, 1, 1, 1, 1, 1]).extend(24);
pub const SHIELD: Field = Field::new("shield", 12, 1, &[0, 2, 2, 2]).extend(26);
pub const GLASSES: Field = Field::new("glasses", 27, 3, &[0; 4]);
pub const SHELL: Field = Field::new("shell", 29, 7, &[0; 8]);

/// The first three bits of the haircut stay in the original look. This
/// bit travels in gear but survives presets and grants no effects.
pub const HAIR_BANK: Field = Field::new("hairBank", 13, 1, &[0; 2]);
pub const SLOTS: &[Field] = &[
    SWORD, SHIELD, BASE, SHIRT, LEGS, FEET, COAT, NECK, WAIST, SHOULDERS, ARMS, GLASSES, SHELL,
];

/// Eight signed four-bit adjustments. Zero is the neutral rest profile
/// for all v1 records. The full range of every field is valid.
pub const SHOULDERS_WIDTH: Field = Field::new("shoulderWidth", 0, 15, &[]);
pub const CHEST: Field = Field::new("chest", 4, 15, &[]);
pub const WAIST_SIZE: Field = Field::new("waistSize", 8, 15, &[]);
pub const BELLY: Field = Field::new("belly", 12, 15, &[]);
pub const HIP_WIDTH: Field = Field::new("hipWidth", 16, 15, &[]);
pub const SEAT: Field = Field::new("seat", 20, 15, &[]);
pub const THIGHS: Field = Field::new("thighs", 24, 15, &[]);
pub const BICEPS: Field = Field::new("armsSize", 28, 15, &[]);
pub const PHYSIQUE: &[Field] = &[
    SHOULDERS_WIDTH,
    CHEST,
    WAIST_SIZE,
    BELLY,
    HIP_WIDTH,
    SEAT,
    THIGHS,
    BICEPS,
];

pub const EVERYDAY: u32 = FEET.set(LEGS.set(SHIRT.set(0, 1), 2), 1);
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

/// A hostile fighter from a seed: a look and a kit with every choice in
/// range, always armed, in the dark reds and blacks its side wears. The
/// same seed is the same raider everywhere it is drawn.
pub fn raider(seed: u32) -> (u32, u32) {
    let mut state = seed;
    let mut roll = |choices: u32| {
        state = state.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
        (word ^ (word >> 22)) % choices
    };
    let frame = roll(2);
    let mut look = 0;
    for (field, choice) in [
        (FRAME, frame),
        (HAIR, roll(6)),
        (BEARD, (1 - frame) * roll(2)),
        (SKIN, roll(8)),
        (HAIR_COLOR, roll(8)),
        (EYES, roll(8)),
        // Never slighter than the starters.
        (HEIGHT, 3 + roll(4)),
        (BUILD, 3 + roll(5)),
        (DYE, [2, 6][roll(2) as usize]),
        (FACE, roll(8)),
        (TRIM, [1, 6][roll(2) as usize]),
        (NOSE, roll(8)),
    ] {
        look = field.set(look, choice);
    }
    let mut gear = EVERYDAY;
    for (slot, choice) in [
        (SWORD, 1),
        (LEGS, roll(3)),
        (FEET, 1 + roll(2)),
        (COAT, roll(2)),
        (SHOULDERS, roll(2)),
        (ARMS, roll(2)),
        (NECK, roll(2)),
        (WAIST, roll(2)),
        (SHIELD, u32::from(roll(4) == 0)),
    ] {
        gear = slot.set(gear, choice);
    }
    (look, gear)
}

/// The nine arena drops keep their original indices in saved loot. A drop
/// unlocks the ranked variants of that slot with the same grant. Equipping
/// the drop directly uses its original choice.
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
pub fn wearing(gear: u32, item: usize) -> u32 {
    let (slot, choice) = ITEMS[item];
    slot.set(gear, choice)
}

/// Bounds-check every choice, including reserved bits, before committing,
/// applying a receipt or accepting a handoff. A choice with a rank must be
/// among the `owned` items, however they were come by.
pub fn allowed(look: u32, gear: u32, owned: u16) -> bool {
    let within = |fields: &[Field], word: u32| {
        let mut remaining = word;
        for field in fields {
            remaining &= !field.bits();
            let choice = field.read(word);
            let free = match field.ranks.get(choice as usize) {
                _ if field.ranks.is_empty() => true,
                Some(0) => true,
                Some(&rank) => ITEMS
                    .iter()
                    .position(|&(slot, c)| slot.key == field.key && slot.ranks[c as usize] == rank)
                    .is_some_and(|item| owned >> item & 1 == 1),
                None => false,
            };
            if !free {
                return false;
            }
        }
        remaining == 0
    };
    within(FEATURES, look) && within(SLOTS, gear & !HAIR_BANK.bits())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kit(pub u32);

impl Kit {
    pub const fn get(self, slot: Field) -> u32 {
        slot.read(self.0)
    }

    pub const fn haircut(self, look: u32) -> u32 {
        HAIR.read(look) + 8 * self.get(HAIR_BANK)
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
    fn a_raider_is_a_valid_armed_character_and_seeds_differ() {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..2000u32 {
            let (look, gear) = raider(seed);
            assert_eq!(raider(seed), (look, gear), "the same seed, the same raider");
            assert!(
                allowed(look, gear, u16::MAX),
                "seed {seed}: {look:#x} {gear:#x}"
            );
            let kit = Kit(gear);
            assert!(
                kit.has(SWORD) && !kit.flight(),
                "seed {seed}: armed, on foot"
            );
            assert!(HEIGHT.read(look) >= 3 && BUILD.read(look) >= 3);
            seen.insert((look, gear));
        }
        assert!(seen.len() > 1500, "{} distinct raiders of 2000", seen.len());
    }

    #[test]
    fn each_ranked_variant_has_one_arena_unlock() {
        for slot in SLOTS {
            for (choice, &rank) in slot.ranks.iter().enumerate() {
                if rank == 0 {
                    continue;
                }
                let item = ITEMS
                    .iter()
                    .position(|&(s, c)| s.key == slot.key && s.ranks[c as usize] == rank)
                    .unwrap();
                let gear = slot.set(EVERYDAY, choice as u32);
                assert!(allowed(0, gear, 1 << item));
                assert!(!allowed(0, gear, !(1 << item)));
            }
        }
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
    fn new_choices_are_rank_checked_including_invalid_upper_values() {
        let mut used = HAIR_BANK.bits();
        let old = starter("Lyra");
        for &field in SLOTS {
            assert_eq!(field.bits() & used, 0);
            used |= field.bits();
            for value in 0..=field.read(u32::MAX) {
                let gear = field.set(EVERYDAY, value);
                for rank in 0..=MAX_RANK {
                    assert_eq!(
                        allowed(old, gear, earned(rank)),
                        field.ranks.get(value as usize).is_some_and(|r| rank >= *r),
                        "{} at {value}",
                        field.key
                    );
                }
            }
        }
        assert_eq!(used, u32::MAX);
        for cut in 0..16 {
            let styled = HAIR.set(old, cut % 8);
            let gear = HAIR_BANK.set(EVERYDAY, cut / 8);
            assert!(allowed(styled, gear, 0));
            assert_eq!(Kit(gear).haircut(styled), cut);
            assert_eq!(HAIR.set(styled, HAIR.read(old)), old);
        }
    }

    #[test]
    fn all_v1_equipment_and_effects_are_unchanged() {
        let mut counts = [0; 6];
        for bits in 0..8192 {
            let kit = Kit(bits);
            if kit.get(LEGS) == 3 || kit.get(FEET) == 3 {
                continue;
            }
            for rank in 0..=MAX_RANK {
                if allowed(0, bits, earned(rank)) {
                    counts[rank as usize] += 1;
                }
            }
        }
        assert_eq!(counts, [12, 24, 48, 96, 768, 4608]);
    }

    #[test]
    fn grants_depend_on_the_actual_slot_even_under_a_coat() {
        let basic = Kit(EVERYDAY);
        let flying = Kit(BASE.set(COAT.set(EVERYDAY, 1), 1));
        assert!(!basic.flight());
        assert!(flying.flight());
        assert!(!Kit(BASE.set(flying.0, 0)).flight());
        let steel = Kit(SHIELD.set(ARMS.set(SHOULDERS.set(FEET.set(0, 2), 1), 1), 1));
        assert_eq!(steel.received(4, true), 0);
        assert_eq!(steel.received(12, false), 9);
        assert_eq!(basic.received(12, false), 12);
        assert_eq!(Kit(SWORD.set(0, 1)).strike(10), 15);
        assert_eq!(basic.strike(10), 10);
    }
}
