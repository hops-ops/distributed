//! What a sculptor cut: how far out its side is, all around it and all the way
//! up.
use std::{
    array::from_fn,
    f32::consts::{SQRT_2, TAU},
};

/// So many places around it, as many on each quarter, and so many up it.
pub const AROUND: usize = 192;
pub const UP: usize = 25;

/// How far its side is from its upright axis, as a part of half of its box.
#[derive(PartialEq)]
pub struct Relief {
    far: [[f32; AROUND]; UP],
    /// The mean of its square.
    pub(super) square: f32,
}

impl std::fmt::Debug for Relief {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Relief({})", self.square)
    }
}

impl Relief {
    /// From how far out it is at a turn (radians) and at a height from 0 to 1.
    pub fn of(side: impl Fn(f32, f32) -> f32) -> Self {
        let up = |z: usize| z as f32 / (UP - 1) as f32;
        let turn = |i: usize| i as f32 * TAU / AROUND as f32;
        let far = from_fn(|z| from_fn(|i| side(turn(i), up(z)).clamp(0.05, SQRT_2)));
        let rows = far.iter().flatten();
        let square = rows.map(|r| r * r).sum::<f32>() / (AROUND * UP) as f32;
        Self { far, square }
    }

    /// So many places further around than something in this direction from the
    /// axis.
    fn beside(&self, [x, y]: [f32; 2], z: f32, by: f32) -> f32 {
        let split = |v: f32| (v as usize, v.fract());
        let (i, a) = split((y.atan2(x) / TAU).rem_euclid(1.) * AROUND as f32 + by + AROUND as f32);
        let (row, b) = split(z.clamp(0., 1.) * (UP - 1) as f32);
        let mix = |[p, q]: [f32; 2], t: f32| p + (q - p) * t;
        let on = |row: usize| mix([i, i + 1].map(|i| self.far[row][i % AROUND]), a);
        mix([on(row), on((row + 1).min(UP - 1))], b)
    }

    pub(super) fn at(&self, on: [f32; 2], z: f32) -> f32 {
        self.beside(on, z, 0.)
    }

    /// How deep it lies between what stands out on both sides of it, or above and
    /// below, from 0 to 1.
    pub fn hollow(&self, on: [f32; 2], z: f32) -> f32 {
        const WIDE: f32 = 3.;
        let own = self.at(on, z);
        let rows = 2. / (UP - 1) as f32;
        let level = self.beside(on, z, WIDE) + self.beside(on, z, -WIDE);
        let upright = self.at(on, z - rows).min(self.at(on, z + rows));
        let rims = 0.5 * level.max(own + upright);
        ((rims - own) / (own * WIDE * TAU / AROUND as f32)).clamp(0., 1.)
    }
}
