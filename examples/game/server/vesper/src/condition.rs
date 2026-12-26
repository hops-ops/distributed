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
}

/// A covering garment intercepts the wear. In particular a covered
/// Skyweave still grants flight but does not take a rip through the jeans.
impl Closet {
    fn visible(kit: Kit) -> [Option<usize>; 8] {
        let top = if kit.has(COAT) {
            2
        } else if kit.has(SHIRT) {
            1
        } else {
            0
        };
        let legs = match kit.get(LEGS) {
            1 => 5,
            2 => 6,
            _ if kit.has(COAT) => 7,
            _ if kit.has(BASE) => 4,
            _ => 3,
        };
        [
            Some(top),
            Some(legs),
            match kit.get(FEET) {
                1 => Some(8),
                2 => Some(9),
                _ => None,
            },
            kit.has(NECK).then_some(10),
            kit.has(WAIST).then_some(11),
            kit.has(SHOULDERS).then_some(12),
            kit.has(ARMS).then_some(13),
            if kit.has(SHIELD) {
                Some(15)
            } else {
                kit.has(SWORD).then_some(14)
            },
        ]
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

    pub fn project(self, kit: Kit) -> u32 {
        let mut result = 0;
        for (index, id) in Self::visible(kit).into_iter().enumerate() {
            if let Some(id) = id {
                let word = if id < 8 { self.cloth } else { self.armor };
                result |= ((word >> ((id % 8) * 4)) & 15) << (index * 4);
            }
        }
        result
    }

    pub fn mark(&mut self, kit: Kit, slots: &[usize], flags: u32) {
        let ids = Self::visible(kit);
        for slot in slots {
            if let Some(id) = ids[*slot] {
                let word = if id < 8 {
                    &mut self.cloth
                } else {
                    &mut self.armor
                };
                *word |= (flags & 15) << ((id % 8) * 4);
            }
        }
    }

    pub fn wash(&mut self, kit: Kit) {
        for id in Self::visible(kit).into_iter().flatten() {
            let word = if id < 8 {
                &mut self.cloth
            } else {
                &mut self.armor
            };
            *word &= !(MUD << ((id % 8) * 4));
        }
    }

    /// Permanent damage can arrive out of order across a door. A late
    /// record must never reapply washed soil or erase a newer tear.
    pub fn retain_damage(&mut self, earlier: Self) {
        self.cloth |= earlier.cloth & !0x4444_4444;
        self.armor |= earlier.armor & !0x4444_4444;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EVERYDAY;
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
        let coat = Kit(COAT.set(EVERYDAY.into(), 1) as u16);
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
