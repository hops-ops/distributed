//! Spring outlets sit on a shelf above a wet, traversable plunge pool.
//! Sampling the actual collision floor gives the server, predictor, and
//! foreground geometry the same placement at all terrain detail settings.
use super::{grid, PitRoomContext, PitRoomLayout, Sites};
use crate::{
    arena::HALF,
    mobpit::{drainage::BASIN, living, DOOR_HALF},
};
use std::f32::consts::TAU;

const BASE_WATER: f32 = -BASIN.bank;

fn unit(seed: u32) -> f32 {
    grid::unit(distributed_game_world::variation(seed))
}
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn offset(p: [f32; 2], v: [f32; 2], t: f32) -> [f32; 2] {
    [p[0] + v[0] * t, p[1] + v[1] * t]
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallSite {
    pub pool: [f32; 2],
    pub lip: [f32; 2],
    pub height: f32,
    pub forward: [f32; 2],
    pub width: f32,
    pub seed: u32,
    pub bank: f32,
}
impl FallSite {
    pub fn cross(self) -> [f32; 2] {
        [-self.forward[1], self.forward[0]]
    }
    /// Three intersecting cylinders across the rock shelf. The pool and the
    /// falling jet are open. The top is absolute, independent of the sloping bed.
    pub fn ledge(self) -> [([f32; 2], f32, f32); 3] {
        let center = offset(self.lip, self.forward, -0.69);
        [-0.42, 0., 0.42].map(|v| {
            (
                offset(center, self.cross(), self.width * v),
                0.59,
                self.height,
            )
        })
    }

    pub fn drop(self) -> f32 {
        self.height - BASE_WATER
    }

    /// The rock lip is a spring outlet, supplied by the same routed water
    /// as the receiving pool. A full lake broadens the curtain while a
    /// falling head reduces the energy of spray at its foot.
    pub fn supply(self, ctx: &PitRoomContext, seconds: f64, level: f32) -> [f32; 2] {
        let p = living::world(ctx, self.lip);
        let water = living::runoff(ctx.seed, p, seconds);
        let perennial = 0.05 + unit(self.seed ^ 984) * 0.14;
        let discharge =
            (perennial + water.storage * 0.61 + water.overflow * 0.55 + water.melt * 0.27).min(1.);
        let plunge = ((self.height - level).max(0.) / 2.5).sqrt();
        [discharge, (discharge * plunge).min(1.1)]
    }
}

fn clear(layout: &PitRoomLayout, p: [f32; 2], r: f32) -> bool {
    let [x, y] = p;
    let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
        x + r >= x0 && x - r <= x1 && y + r >= y0 && y - r <= y1
    };
    x.abs().max(y.abs()) < HALF - 1.0 - r
        && x.abs().min(y.abs()) > 3.2 + r
        && !(x.abs().max(y.abs()) > HALF - 4.0 && x.abs().min(y.abs()) < DOOR_HALF + 1.0)
        && layout.holes.iter().all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout.ramps.iter().all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout
            .platforms
            .iter()
            .all(|h| !inside(h.x0, h.y0, h.x1, h.y1))
        && layout
            .obstacles
            .iter()
            .all(|o| distance(p, [o.x, o.y]) > o.r + r + 0.4)
}

pub(super) fn survey(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    sites: &Sites,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<FallSite> {
    if layout.boss {
        return None;
    }
    let seed = grid::mix(ctx.seed, 0xca45, ctx.x, ctx.y);
    let garden = sites.garden;
    let mut best: Option<(f32, FallSite)> = None;
    let valid = |p: [f32; 2], r: f32| {
        clear(layout, p, r)
            && sites
                .cylinders()
                .all(|(q, radius, _)| distance(p, q) > r + radius + 0.32)
            && layout
                .mobs
                .iter()
                .all(|m| distance(p, [m.x, m.y]) > r + 0.58)
            && (p[0].abs() - 4.5).hypot(p[1].abs() - 4.5) > r + 0.78
            && garden.is_none_or(|g| {
                [
                    p,
                    [p[0] - r, p[1] - r],
                    [p[0] + r, p[1] - r],
                    [p[0] + r, p[1] + r],
                    [p[0] - r, p[1] + r],
                ]
                .iter()
                .all(|&[x, y]| !g.contains(x, y))
            })
    };
    for ix in -8..=8 {
        for iz in -8..=8 {
            let key = grid::mix(seed, 0x2ab, ix, iz);
            let pool = [
                ix as f32 * 1.9 + (unit(key ^ 57) - 0.5) * 0.8,
                iz as f32 * 1.9 + (unit(key ^ 29) - 0.5) * 0.8,
            ];
            if pool[0].abs().max(pool[1].abs()) < 8. || !valid(pool, 1.05) {
                continue;
            }
            let Some(bed) = ground(pool[0], pool[1]) else {
                continue;
            };
            if bed > BASE_WATER - 0.34 {
                continue;
            }
            for dir in 0..8 {
                let a = dir as f32 * TAU / 8.;
                let forward = [a.cos(), a.sin()];
                let source = offset(pool, forward, -2.3);
                if !valid(source, 1.15) {
                    continue;
                }
                let Some(bank) = ground(source[0], source[1]) else {
                    continue;
                };
                if bank < BASE_WATER + 0.20 || bank - bed < 0.76 {
                    continue;
                }
                let side = [-forward[1], forward[0]];
                let width = 1.15 + unit(key ^ 143) * 0.66;
                let foot = offset(pool, forward, -0.40);
                let bounds = [
                    offset(foot, side, width * 0.57),
                    offset(foot, side, -width * 0.57),
                    offset(source, side, width * 0.65),
                    offset(source, side, -width * 0.65),
                ];
                if bounds
                    .iter()
                    .any(|&p| !valid(p, 0.15) || ground(p[0], p[1]).is_none())
                {
                    continue;
                }
                let wet_width = bounds[..2]
                    .iter()
                    .all(|&p| ground(p[0], p[1]).is_some_and(|h| h < BASE_WATER - 0.12));
                if !wet_width {
                    continue;
                }
                let lip_position = offset(source, forward, 1.13);
                if !valid(lip_position, width * 0.56) {
                    continue;
                }
                // A high spring on a steep valley side carries more
                // head than a small seep emerging above a lowland cut.
                let upland = living::altitude(ctx.seed, living::world(ctx, source));
                let shoulder = ground(source[0] - forward[0], source[1] - forward[1])
                    .unwrap_or(bank)
                    .max(bank);
                let relief = (shoulder - bed).clamp(0.76, 2.5);
                let height = (shoulder + 0.38 + upland * 0.97 + relief * 0.30)
                    .max(BASE_WATER + 1.91 + 0.38 * upland);
                let candidate = FallSite {
                    pool,
                    lip: lip_position,
                    height,
                    forward,
                    width,
                    seed: key,
                    bank,
                };
                if !candidate
                    .ledge()
                    .iter()
                    .all(|&(p, radius, _)| valid(p, radius))
                {
                    continue;
                }
                let score = (bank - bed).min(2.5) * 0.58
                    + unit(key ^ (dir as u32 * 13)) * 0.42
                    + (pool[0].abs().max(pool[1].abs()) - 8.) * 0.018;
                if best.is_none_or(|(rank, _)| score > rank) {
                    best = Some((score, candidate));
                }
            }
        }
    }
    best.map(|(_, s)| s)
}
