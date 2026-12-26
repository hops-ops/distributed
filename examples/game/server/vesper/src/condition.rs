//! Vesper appearance only. No damage values, grants or item ownership are
//! read from these fields. An account stores the body and one nibble per
//! item. Peers see the body and just the pieces currently being worn.
use super::{Kit, ARMS, BASE, COAT, FEET, LEGS, NECK, SHIELD, SHIRT, SHOULDERS, SWORD, WAIST};

pub const LEFT: u32 = 1;
pub const RIGHT: u32 = 2;
pub const MUD: u32 = 4;
pub const CHAR: u32 = 8;
pub const DRY_MASK: u32 = 0x00ff_ffff;

// Position in the visible outfit word, independently of the closet index.
pub const TOP: usize = 0;
pub const BOTTOM: usize = 1;
pub const SHOES: usize = 2;
pub const COWL: usize = 3;
pub const BELT: usize = 4;
pub const HARNESS: usize = 5;
pub const BRACERS: usize = 6;
pub const HANDS: usize = 7;

/// Each side has a separate bruise intensity at the front and back.
/// Soil and soot travel with the skin. Rain and exertion are transient.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Body(pub u32);
pub const SOIL: usize = 4;
pub const SOOT: usize = 5;
pub const WATER: usize = 6;
pub const SWEAT: usize = 7;

impl Body {
    pub fn get(self, channel: usize) -> u32 {
        (self.0 >> (channel * 4)) & 15
    }
    pub fn strength(self, channel: usize) -> f32 {
        self.get(channel) as f32 / 15.
    }
    pub fn put(&mut self, channel: usize, value: u32) {
        let shift = channel * 4;
        self.0 = (self.0 & !(15 << shift)) | (value.min(15) << shift);
    }
    pub fn peak(&mut self, channel: usize, value: u32) {
        self.put(channel, self.get(channel).max(value));
    }
    pub fn heal(&mut self, amount: u32) {
        for ch in 0..4 {
            self.put(ch, self.get(ch).saturating_sub(amount));
        }
    }

    /// 0/1 are left/right from the front. 2/3 are the same sides from
    /// behind. +X is forward at yaw zero, +Y is the player's left.
    pub fn sector(yaw: f32, source: [f32; 2]) -> usize {
        let (s, c) = yaw.sin_cos();
        let [x, y] = source;
        let rear = c * x + s * y < 0.;
        usize::from(c * y - s * x < 0.) + 2 * usize::from(rear)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Closet {
    pub cloth: u32,
    pub armor: u32,
    pub pieces: [u32; 4],
}

/// A covering garment intercepts the wear. In particular a covered
/// Skyweave still grants flight but does not take a rip through the jeans.
impl Closet {
    fn visible(kit: Kit) -> [Option<usize>; 8] {
        // The first sixteen indices are the persisted v1 closet. Reserve
        // a separate nibble for each additional piece, regardless of dye.
        let top = match kit.get(COAT) {
            0 => match kit.get(SHIRT) {
                n @ 0..=1 => n,
                n => 16 + (n - 2),
            },
            1 => 2,
            n => 20 + (n - 2),
        };
        let legs = match kit.get(LEGS) {
            0 if kit.get(COAT) == 1 => 7,
            0 if kit.has(BASE) => 4,
            0 => 3,
            1 => 5,
            2 => 6,
            n => 25 + (n - 3),
        };
        let item = |field, old, new| match kit.get(field) as usize {
            0 => None,
            1 => Some(old),
            n => Some(new + n - 2),
        };
        [
            Some(top as usize),
            Some(legs as usize),
            match kit.get(FEET) {
                0 => None,
                n @ 1..=2 => Some(7 + n as usize),
                n => Some(29 + (n as usize - 3)),
            },
            item(NECK, 10, 34),
            item(WAIST, 11, 36),
            item(SHOULDERS, 12, 38),
            item(ARMS, 13, 40),
            item(SHIELD, 15, 46).or_else(|| item(SWORD, 14, 42)),
        ]
    }

    fn word(&mut self, id: usize) -> &mut u32 {
        match id / 8 {
            0 => &mut self.cloth,
            1 => &mut self.armor,
            n => &mut self.pieces[n - 2],
        }
    }

    /// The fitting room knows the visible word only. Keep the marks for
    /// unchanged pieces while a different slot is being previewed.
    pub fn preview(wear: u32, from: Kit, to: Kit) -> u32 {
        let mut result = 0;
        for (slot, (old, new)) in Self::visible(from)
            .into_iter()
            .zip(Self::visible(to))
            .enumerate()
        {
            if old.is_some() && old == new {
                result |= wear & (15 << (4 * slot));
            }
        }
        result
    }

    pub fn project(mut self, kit: Kit) -> u32 {
        let mut result = 0;
        for (index, id) in Self::visible(kit).into_iter().enumerate() {
            if let Some(id) = id {
                let word = *self.word(id);
                result |= ((word >> ((id % 8) * 4)) & 15) << (index * 4);
            }
        }
        result
    }

    pub fn mark(&mut self, kit: Kit, slots: &[usize], flags: u32) {
        let ids = Self::visible(kit);
        for slot in slots {
            if let Some(id) = ids[*slot] {
                let word = self.word(id);
                *word |= (flags & 15) << ((id % 8) * 4);
            }
        }
    }

    pub fn wash(&mut self, kit: Kit) {
        for id in Self::visible(kit).into_iter().flatten() {
            let word = self.word(id);
            *word &= !(MUD << ((id % 8) * 4));
        }
    }

    /// Permanent damage can arrive out of order across a door. A late
    /// record must never reapply washed soil or erase a newer tear.
    pub fn retain_damage(&mut self, earlier: Self) {
        self.cloth |= earlier.cloth & !0x4444_4444;
        self.armor |= earlier.armor & !0x4444_4444;
        for (word, old) in self.pieces.iter_mut().zip(earlier.pieces) {
            *word |= old & !0x4444_4444;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EVERYDAY;
    #[test]
    fn every_wearable_has_its_own_persistent_record() {
        let mut ids = std::collections::BTreeSet::new();
        let mut record = |slot: usize, gear| {
            let kit = Kit(gear);
            let id = Closet::visible(kit)[slot].unwrap();
            assert!(ids.insert(id), "duplicate closet item {id}");
            let mut items = Closet::default();
            items.mark(kit, &[slot], MUD | LEFT);
            assert_eq!(items.project(kit), (MUD | LEFT) << (slot * 4));
            let mut after = Closet::default();
            after.retain_damage(items);
            items.wash(kit);
            assert_eq!(after, items);
            assert_eq!(items.project(kit), LEFT << (slot * 4));
        };
        for (field, slot) in [
            (SHIRT, TOP),
            (COAT, TOP),
            (LEGS, BOTTOM),
            (FEET, SHOES),
            (NECK, COWL),
            (WAIST, BELT),
            (SHOULDERS, HARNESS),
            (ARMS, BRACERS),
            (SWORD, HANDS),
            (SHIELD, HANDS),
        ] {
            let first = if field.key == "shirt" { 0 } else { 1 };
            for value in first..field.ranks.len() as u32 {
                record(slot, field.set(0, value));
            }
        }
        for underwear in [0, BASE.set(0, 1), COAT.set(0, 1)] {
            record(BOTTOM, underwear);
        }
        assert_eq!(
            ids.into_iter().collect::<Vec<_>>(),
            (0..48).collect::<Vec<_>>()
        );
    }

    #[test]
    fn contact_and_healing_preserve_independent_channels() {
        let mut body = Body::default();
        for (point, zone) in [
            ([1., 2.], 0),
            ([1., -1.], 1),
            ([-1., 2.], 2),
            ([-1., -2.], 3),
        ] {
            assert_eq!(Body::sector(0., point), zone);
            assert_eq!(Body::sector(std::f32::consts::PI, point), 3 - zone);
            body.put(zone, zone as u32 + 1);
        }
        body.put(SWEAT, 21);
        body.put(SOIL, 13);
        body.heal(2);
        assert_eq!(body.0, 0xf00d_2100);
        assert_eq!(body.strength(SWEAT), 1.);
    }

    #[test]
    fn changing_clothes_and_washing_never_transfer_or_repair_tears() {
        let day = Kit(EVERYDAY);
        let coat = Kit(COAT.set(EVERYDAY, 1));
        let base = Kit(0);
        let mut wardrobe = Closet::default();
        wardrobe.mark(day, &[TOP, BOTTOM], LEFT | MUD);
        wardrobe.mark(coat, &[TOP], RIGHT | CHAR);
        assert_eq!(wardrobe.project(day), 0x55);
        assert_eq!(wardrobe.project(coat), 0x5a);
        assert_eq!(Closet::preview(0x55, day, coat), 0x50);
        assert_eq!(Closet::preview(0x55, day, day), 0x55);
        assert_eq!(Closet::preview(0x55, day, base), 0);
        assert_eq!(wardrobe.project(base), 0);
        let old = wardrobe;
        wardrobe.wash(day);
        wardrobe.retain_damage(old);
        assert_eq!(wardrobe.project(day), 0x11);
        assert_eq!(wardrobe.project(coat), 0x1a);
        wardrobe.mark(base, &[BOTTOM], RIGHT);
        assert_eq!(wardrobe.project(Kit(1)), 0);
        assert_eq!(wardrobe.project(base), 0x20);
    }
}
