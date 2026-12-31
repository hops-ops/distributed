//! Snow that a bough of an evergreen can no longer hold. It slides off within half a
//! second and strips what is below. Lumps drop to the ground, and the powder that comes
//! off them hangs in the air and drifts away.
use distributed_game_world::architecture::Point;
use game_sim::grid::{hash32, unit};

/// For so long the air shows it, and then snow gathers on the bough again (s).
const CLEARS: f32 = 6.;
const GATHERS: f32 = 45.;
/// So many boughs of a room can be bare at once. The tree's shader reads two rows for each.
pub(crate) const FALLS: usize = 6;
const PUFFS: u32 = 170;
/// So much of the wind is left between trees.
const SHELTERED: f32 = 0.35;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Fall {
    /// Where the bough begins and ends, with the height in the middle, and the ground.
    pub bough: [Point; 2],
    pub ground: f32,
    pub age: f32,
    pub key: u32,
}

/// A cloud of powder, or a lump: where in the room, how large, how dense and which.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Puff {
    pub at: Point,
    pub radius: f32,
    pub alpha: f32,
    pub key: f32,
    pub lump: bool,
}

/// How far a lump has dropped after that time (m), and how fast it is then. The air soon
/// lets it go no faster.
fn dropped(t: f32) -> [f32; 2] {
    const FAST: f32 = 7.;
    const SOON: f32 = 0.7;
    let left = (-t / SOON).exp();
    [FAST * (t - SOON * (1. - left)), FAST * (1. - left)]
}

impl Fall {
    /// `wind` in the axes of the room (m/s).
    pub fn puffs(&self, wind: [f32; 2]) -> impl Iterator<Item = Puff> + '_ {
        let count = if self.age < CLEARS { PUFFS } else { 0 };
        let [foot, end] = self.bough;
        let long = (0..3).map(|k| (end[k] - foot[k]).powi(2)).sum::<f32>();
        // A long bough drops more.
        let much = 0.6 + 0.4 * long.sqrt().min(2.5);
        (0..count).filter_map(move |i| {
            let key = hash32(self.key ^ i.wrapping_mul(0x9e37_79b9));
            let [along, late, deep, far, turn, size] =
                std::array::from_fn(|k| unit(hash32(key ^ (k as u32 + 1) << 24)));
            // It begins to slide near the end and takes the rest along.
            let t = self.age - 0.5 * (along - 0.75_f32).abs() - 0.15 * late;
            if t <= 0. {
                return None;
            }
            let from = [0, 1, 2].map(|k| foot[k] + along * (end[k] - foot[k]));
            let lump = i % 5 == 0;
            // Powder leaves the lumps anywhere on their way.
            let falls = if lump { t } else { t.min(1.5 * deep) };
            let s = t - falls;
            let [drop, speed] = dropped(falls);
            let (sin, cos) = (std::f32::consts::TAU * turn).sin_cos();
            // The air stops it, and carries it off at the pace of the wind.
            let stop = |rate: f32| 1. - (-rate * s).exp();
            let out = much * ((0.10 + 0.70 * far) * stop(2.0) + 0.25 * far * falls.min(1.));
            let carried = s - 0.6 * (1. - (-s / 0.6).exp());
            let y = from[1] - drop - speed * stop(3.2) / 3.2 - 0.28 * s;
            if lump && y < self.ground {
                return None;
            }
            let [radius, alpha] = if lump {
                [0.02 + 0.07 * size * size, 0.95]
            } else {
                let thin = 1. - (s / (CLEARS - 2.2)).min(1.);
                [
                    much * (0.10 + 0.62 * stop(1.2)) * (0.55 + 0.9 * size),
                    0.8 * thin * thin / (1. + 1.9 * stop(1.2)),
                ]
            };
            (alpha > 0.01).then_some(Puff {
                at: [
                    from[0] + out * cos + SHELTERED * wind[0] * carried,
                    y.max(self.ground + 0.3 * radius),
                    from[2] + out * sin + SHELTERED * wind[1] * carried,
                ],
                radius,
                alpha,
                key: size + turn,
                lump,
            })
        })
    }
}

/// The boughs of a room that dropped theirs, the last one first.
#[derive(Default)]
pub(crate) struct Boughs {
    pub falls: Vec<Fall>,
    count: u32,
    wait: f32,
}

impl Boughs {
    /// `eager` is how often one lets go in a minute, `pick` finds the bough for a number.
    /// While as many are bare as the shader knows, no other one does.
    pub fn advance(
        &mut self,
        dt: f32,
        eager: f32,
        seed: u32,
        pick: impl FnOnce(u32) -> Option<([Point; 2], f32)>,
    ) {
        for fall in &mut self.falls {
            fall.age += dt;
        }
        self.falls.retain(|fall| fall.age < GATHERS);
        self.wait -= dt * eager / 60.;
        if self.wait > 0. || eager <= 0. {
            return;
        }
        self.count += 1;
        let key = hash32(seed ^ hash32(self.count));
        self.wait = 0.4 + 1.2 * unit(hash32(key ^ 1));
        if self.falls.len() == FALLS {
            return;
        }
        if let Some((bough, ground)) = pick(key) {
            let age = 0.;
            self.falls.insert(
                0,
                Fall {
                    bough,
                    ground,
                    age,
                    key,
                },
            );
        }
    }

    /// Two rows for each, as wood/bough.wgsl reads them: the foot and the age, then the
    /// end and how bare the bough is still.
    pub fn rows(&self) -> [[f32; 4]; 2 * FALLS] {
        let mut rows = [[0.; 4]; _];
        for (to, fall) in rows.as_chunks_mut::<2>().0.iter_mut().zip(&self.falls) {
            let [[a, b, c], [d, e, f]] = fall.bough;
            let k = (1.4 * fall.age / GATHERS - 0.4).clamp(0., 1.);
            *to = [
                [a, b, c, fall.age.max(0.001)],
                [d, e, f, 1. - k * k * (3. - 2. * k)],
            ];
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUGH: [Point; 2] = [[0., 6., 0.], [1.6, 5.4, 0.]];

    fn fall(age: f32) -> Fall {
        Fall {
            bough: BOUGH,
            ground: 0.,
            age,
            key: 77,
        }
    }

    #[test]
    fn it_slides_off_falls_and_drifts_away() {
        assert_eq!(fall(0.).puffs([0.; 2]).count(), 0);
        let mean = |age: f32, wind: [f32; 2], k: usize| {
            let puffs: Vec<_> = fall(age).puffs(wind).collect();
            assert!(puffs.len() > 20, "{age}: {}", puffs.len());
            puffs.iter().map(|p| p.at[k]).sum::<f32>() / puffs.len() as f32
        };
        let heights = [0.3, 0.9, 1.6, 3.].map(|age| mean(age, [0.; 2], 1));
        assert!(heights.is_sorted_by(|a, b| a > b), "{heights:?}");
        assert!(mean(3., [4., 0.], 0) > mean(3., [0.; 2], 0) + 1.);
        for age in [0.5, 1.5, 3., 4.9] {
            for puff in fall(age).puffs([3., -2.]) {
                assert!(puff.at[1] >= 0. && puff.alpha <= 1. && puff.radius < 1.7);
                assert!(!puff.lump || puff.radius < 0.1);
            }
        }
        assert_eq!(fall(CLEARS).puffs([0.; 2]).count(), 0);
    }

    /// No puff may jump: between two frames none moves further than something so fast.
    #[test]
    fn every_puff_moves_smoothly() {
        let dt = 1. / 60.;
        let mut last: Vec<Puff> = Vec::new();
        for frame in 1..290 {
            let now: Vec<_> = fall(frame as f32 * dt).puffs([2., 1.]).collect();
            for puff in &now {
                let Some(before) = last.iter().find(|p| p.key == puff.key) else {
                    continue;
                };
                let moved = (0..3)
                    .map(|k| (puff.at[k] - before.at[k]).powi(2))
                    .sum::<f32>();
                assert!(moved.sqrt() < 9. * dt, "{frame}: {before:?} {puff:?}");
            }
            last = now;
        }
    }

    #[test]
    fn boughs_let_go_as_often_as_they_should_and_gather_snow_again() {
        let mut boughs = Boughs::default();
        let mut picked = 0;
        for _ in 0..60 * 600 {
            boughs.advance(1. / 60., 5., 9, |_| {
                picked += 1;
                Some((BOUGH, 0.))
            });
            assert!(boughs.falls.len() <= FALLS);
            assert!(boughs.falls.is_sorted_by_key(|fall| fall.age));
        }
        // As many as can be bare in that time at most.
        assert!((35..=60).contains(&picked), "{picked} in ten minutes");
        for _ in 0..61 {
            boughs.advance(1., 0., 9, |_| unreachable!());
        }
        assert!(boughs.falls.is_empty());
        assert_eq!(boughs.rows(), [[0.; 4]; 2 * FALLS]);
    }
}
