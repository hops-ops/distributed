//! The big sections of broken masonry settle in courses. The small loose
//! bricks are drawn around them. Two slots per lot in the existing damage
//! record let shots and vehicle impacts clear each side independently.
use super::{Building, CitySolid, Damage, Trade, ENTRY, LOTS, MEMBERS, STOREYS, WALL};

pub(super) const PILES: u16 = ENTRY + 2 * LOTS as u16;
const _: () = assert!(PILES as usize + 2 * LOTS <= LOTS * STOREYS * MEMBERS);

impl Building {
    pub(super) fn piles(self) -> [u16; 2] {
        let id = PILES + 2 * u16::from(self.lot);
        [id, id + 1]
    }

    /// Emit in lot coordinates, just like the original structural members.
    /// Leave the middle of the building open between the two doors.
    pub fn debris(self, damage: &Damage, mut emit: impl FnMut(CitySolid)) {
        let Some(first) = (0..=self.floors).find(|&l| !self.standing(damage, l)) else {
            return;
        };
        // A joist failure drops material past the missing deck, while
        // bearing-wall failure puts it directly on top of the intact one.
        let floor = (1..=first)
            .rev()
            .find(|&l| self.covered(damage, l - 1))
            .unwrap_or(0);
        let bottom = self.floor(floor);
        for (right, member) in [false, true].into_iter().zip(self.piles()) {
            let courses = 3 - damage.grade(member);
            if courses == 0 {
                continue;
            }
            let hall = self.trade == Trade::Hall;
            let side = if right { 1. } else { -1. };
            let edge = self.width - WALL - 0.10;
            let mut inner = 1.24_f32;
            let mut outer = edge.min(3.68);
            // Land on the part of the slab outside the stair opening.
            // In a narrow tenement the left heap sits beyond the landing.
            let over_stair = floor > 0 && hall == right;
            let narrow = over_stair && self.width < 4.;
            if over_stair && !narrow {
                let stair = self.stair(floor - 1);
                outer = outer.min(stair.x0.abs().min(stair.x1.abs()) - 0.12);
            }
            // Avoid the surviving stock on the lower floor. The left side
            // of a guild hall also has a short flight to its gallery.
            if self.standing(damage, floor) && right != (hall && floor > 0) {
                outer = outer.min(self.width - 0.94);
            }
            if hall && !right && floor == 0 {
                outer = outer.min(self.width - 2.38);
            }
            inner = inner.min(outer - 0.74);
            let far = self.depth - WALL - 0.16;
            let near = if narrow {
                2.52
            } else if hall && right && floor == 0 {
                2.31
            } else {
                1.76
            };
            let deep = far.min(near + 2.27);
            // A long side can be climbed in ordinary steps. The sheared
            // edge is high enough to catch a bumper or stop a round.
            let step = ((deep - near - 0.46) * 0.5).min(0.52);
            for layer in 0..courses {
                let i = f32::from(layer);
                let a = side * (inner + i * 0.07);
                let b = side * (outer - i * 0.04);
                let c = -side * (near + i * step);
                let d = -side * (deep - i * 0.025);
                emit(CitySolid {
                    x0: a.min(b),
                    x1: a.max(b),
                    y0: c.min(d),
                    y1: c.max(d),
                    base: bottom + i * 0.26,
                    top: bottom + (i + 1.) * 0.26,
                    member,
                });
            }
        }
    }
}
