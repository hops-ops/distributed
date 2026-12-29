//! A spring breaks through a rock band above a surveyed pool. The same
//! signed horizontal coordinates and absolute crest heights feed collision,
//! surface shading, discharge, and the waterfall mesh.
use crate::ecology::Runoff;

pub type Point = [f32; 2];

fn offset(p: Point, axis: Point, distance: f32) -> Point {
    [p[0] + axis[0] * distance, p[1] + axis[1] * distance]
}

fn unit(key: u32) -> f32 {
    (crate::variation(key) >> 8) as f32 / 16_777_216.
}

/// A solid cylinder under a fractured outcrop. The renderer can inset
/// ledges and fit the foot to the local terrain inside this envelope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcrop {
    pub center: Point,
    pub radius: f32,
    pub top: f32,
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub pool: Point,
    pub lip: Point,
    pub forward: Point,
    pub width: f32,
    pub seed: u32,
    pub bank: f32,
    pub height: f32,
    pub datum: f32,
    // Only remember which buttresses found support. Topology is regenerated
    // on demand, never transmitted or stored as a room full of colliders.
    shoulders: u16,
}

impl Spring {
    /// The surface drops in the direction from lip to pool.
    pub fn new(
        pool: Point,
        lip: Point,
        datum: f32,
        bank: f32,
        width: f32,
        height: f32,
        seed: u32,
    ) -> Self {
        let [dx, dy] = [pool[0] - lip[0], pool[1] - lip[1]];
        let d = dx.hypot(dy);
        let forward = if d > 1e-5 { [dx / d, dy / d] } else { [1., 0.] };
        Self {
            pool,
            lip,
            datum,
            bank,
            forward,
            width,
            height,
            seed,
            shoulders: 0,
        }
    }

    pub fn cross(self) -> Point {
        [-self.forward[1], self.forward[0]]
    }

    pub fn point(self, side: f32, ahead: f32) -> Point {
        offset(offset(self.lip, self.cross(), side), self.forward, ahead)
    }

    pub fn drop(self) -> f32 {
        self.height - self.datum
    }

    // Each side of the outlet has a tall rear shoulder, a projecting
    // buttress, an apron and a lower spur reaching back into the bank.
    // The last rock rises immediately behind the source of the water.
    fn rock(self, i: usize) -> Outcrop {
        let key = self.seed ^ (i as u32 + 1).wrapping_mul(0x85eb_ca6b);
        let r = |n| unit(key ^ n);
        let side = if i.is_multiple_of(2) { 1. } else { -1. };
        let rim = self.width * 0.56;
        let (across, back, radius, height) = match i / 2 {
            0 => (rim + 0.34, 1.29, 0.91, 0.89 + r(41) * 0.45),
            1 => (rim + 0.63, 0.36, 0.78, 0.32 + r(38) * 0.46),
            2 => (rim + 1.76, 1.1, 0.92, 0.24 + r(17) * 0.48),
            3 => (rim + 1.11, 2.26, 1.03, 0.41 + r(23) * 0.60),
            _ => (0., 1.86, 1.05, 1.03 + r(72) * 0.24),
        };
        let center = self.point(
            side * (across + 0.28 * (r(9) - 0.5)),
            -back + 0.21 * (r(75) - 0.5),
        );
        Outcrop {
            center,
            radius: radius * (0.91 + r(55) * 0.18),
            top: self.bank + height * (self.height - self.bank).max(0.),
            seed: key,
        }
    }

    /// Extend each side only as far as the terrain and gameplay clearances
    /// allow. Dry connected banks can support higher outlets than isolated
    /// boulders. The front stays open for swimmers and loose ice.
    pub fn seat(
        mut self,
        clear: impl Fn(Point, f32) -> bool,
        ground: impl Fn(Point) -> Option<f32>,
    ) -> Self {
        self.shoulders = 0;
        for i in 0..9 {
            let rock = self.rock(i);
            if !clear(rock.center, rock.radius)
                || ground(rock.center).is_none_or(|h| h < self.datum - 0.22)
            {
                continue;
            }
            if (4..8).contains(&i) && self.shoulders & (1 << (i % 2)) == 0 {
                continue;
            }
            self.shoulders |= 1 << i;
        }
        let breadth = (self.shoulders.count_ones() as f32 / 7.).min(1.);
        self.height += breadth * (0.78 + 1.15 * unit(self.seed ^ 0x624a));
        self
    }

    pub fn outcrops(self) -> impl Iterator<Item = Outcrop> {
        (0..9)
            .filter(move |i| self.shoulders & (1 << i) != 0)
            .map(move |i| self.rock(i))
    }

    /// The top of the rock that lies over the source.
    pub fn cap(self) -> f32 {
        self.height + 0.38 + 0.22 * unit(self.seed ^ 0x0ca9)
    }

    /// The height in each triple is the absolute top of the rock.
    pub fn ledge(self) -> impl Iterator<Item = (Point, f32, f32)> {
        [(-0.69, 0.59, self.height), (-0.98, 0.3, self.cap())]
            .into_iter()
            .flat_map(move |(ahead, radius, top)| {
                [-0.42, 0., 0.42].map(|v| (self.point(self.width * v, ahead), radius, top))
            })
            .chain(self.outcrops().map(|r| (r.center, r.radius, r.top)))
    }

    /// Return normalized discharge and spray energy. A full reservoir
    /// broadens the curtain. A higher tailwater lowers the plunge speed.
    pub fn supply(self, water: Runoff, level: f32) -> [f32; 2] {
        let perennial = 0.05 + unit(self.seed ^ 984) * 0.14;
        let discharge =
            (perennial + water.storage * 0.61 + water.overflow * 0.55 + water.melt * 0.27)
                .clamp(0., 1.);
        let plunge = ((self.height - level).max(0.) / 2.5).sqrt();
        [discharge, (discharge * plunge).min(1.1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_seats_its_shoulders_only_above_supported_clear_land() {
        for seed in [0, 8, 120, u32::MAX] {
            let spring = Spring::new([1.17, 0.], [0., 0.], -0.48, 0.12, 1.66, 1.62, seed);
            let bare = spring.seat(|_, _| true, |_| None);
            assert_eq!(bare, spring);
            let full = spring.seat(|_, _| true, |_| Some(0.1));
            let partial = spring.seat(|p, r| p[1] + r < 0., |_| Some(0.1));
            assert_eq!(full.outcrops().count(), 9);
            assert_eq!(partial.outcrops().count(), 4);
            assert!(full.drop() > partial.drop() && partial.drop() > bare.drop());
            for rock in partial.outcrops() {
                assert!(rock.center[1] + rock.radius < 0.);
            }
            for (center, r, top) in full.ledge() {
                assert!((center[0] - 1.17).hypot(center[1]) > r + 0.5);
                assert!(top > full.bank);
            }
        }
    }
}
