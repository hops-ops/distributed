//! The rock that a spring breaks out of. Its beds run through all of it at the same
//! height, joints split them, and the water runs off the edge of one.
use super::*;
use distributed_game_world::architecture::geology::{bed, ledge, stone};
use game_sim::mobpit::living::FallSite;

pub(super) fn cliff(
    mesh: &mut Architecture,
    site: FallSite,
    terrain: &RoomTerrain,
    rock: [f32; 3],
) {
    let mut rng = Random::new(site.seed ^ 0x5b91);
    // As low as the ground anywhere below it.
    let foot = |[x, y]: [f32; 2], r: f32| {
        (0..8)
            .map(|i| (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos())
            .filter_map(|(s, c)| terrain.surface(x + r * c, y + r * s))
            .map(|(high, _)| high)
            .fold(site.datum, f32::min)
            - 0.15
    };
    let highest = site.outcrops().map(|part| part.top);
    let highest = highest.fold(site.cap(), f32::max);
    // From the top down: where each bed ends below, and how far it stands back. The
    // water runs over the top of one. Thin ones are soft.
    let mut beds = Vec::new();
    let mut low = highest;
    while low > site.datum - 1.5 {
        let soft = rng.range(0., 1.) < 0.30;
        let deep = if soft {
            rng.range(0.10, 0.17)
        } else {
            rng.range(0.30, 0.66)
        };
        let sill = low - site.height;
        low -= if sill > 0.05 { deep.min(sill) } else { deep };
        beds.push((low, if soft { 0.88 } else { 1. }));
    }
    let dip = [rng.range(-0.035, 0.035), rng.range(-0.035, 0.035)];
    let mut pile = |at: [f32; 2], half: [f32; 2], top: f32, floor: f32, turn: f32, seed: u32| {
        let mut high = top;
        for (i, &(low, back)) in beds.iter().enumerate() {
            // What is left of the bed that it ends in may be too thin to stand alone.
            if high - low < if high == top { 0.12 } else { 0. } {
                continue;
            }
            if high < floor {
                break;
            }
            let key = grid::hash32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
            let roll = |k: u32| grid::unit(grid::hash32(key ^ k));
            // The farther down, the wider: what stood out has fallen.
            let wide = back * (0.74 + 0.16 * (top - high) + 0.14 * roll(1)).min(1.);
            let play = [0, 1].map(|k| 0.8 * (1. - wide) * half[k] * (2. * roll(2 + k as u32) - 1.));
            let origin = [at[0] + play[0], low - 0.01, at[1] + play[1]];
            let color = tint(rock, 0.85 + 0.3 * roll(4));
            let size = [half[0] * wide, high - low + 0.01, half[1] * wide];
            bed(mesh, origin, size, turn, dip, color, key);
            high = low;
        }
    };
    for part in site.outcrops() {
        let floor = foot(part.center, part.radius);
        let turn = grid::unit(part.seed) * std::f32::consts::TAU;
        pile(
            part.center,
            [part.radius; 2],
            part.top,
            floor,
            turn,
            part.seed,
        );
    }
    // Behind the water each bed is one ledge. The top one stands out over the others, and
    // the water comes from a dark slot between it and the rock that lies on it.
    const BACK: f32 = -1.28;
    const SLOT: f32 = 0.13;
    let turn = site.cross()[1].atan2(site.cross()[0]);
    let mut layer = |[low, high]: [f32; 2], front: f32, half: f32, seed: u32| {
        let [x, y] = site.point(0., 0.5 * (front + BACK));
        let size = [half, high - low, 0.5 * (front - BACK)];
        let color = tint(rock, 0.85 + 0.3 * grid::unit(seed));
        ledge(mesh, [x, low, y], size, turn, color, seed);
    };
    let floor = foot(site.point(0., -0.62), 0.6);
    let mut high = site.height;
    for (i, &(low, back)) in beds.iter().enumerate() {
        if low > high - 0.05 || high < floor {
            continue;
        }
        let key = grid::hash32(site.seed ^ (i as u32 + 77).wrapping_mul(0x9e37_79b9));
        let roll = |k: u32| grid::unit(grid::hash32(key ^ k));
        let front = if high == site.height {
            -0.02
        } else {
            -0.10 - 0.16 * roll(2) - 0.6 * (1. - back)
        };
        layer(
            [low, high],
            front,
            site.width * (0.70 + 0.12 * roll(1)),
            key,
        );
        high = low;
    }
    let over = site.height + SLOT;
    layer(
        [over, site.cap()],
        -0.62,
        0.62 * site.width,
        site.seed ^ 0x51,
    );
    layer(
        [site.height - 0.02, over + 0.02],
        -1.05,
        0.6 * site.width,
        site.seed ^ 0x52,
    );
    for (i, side) in [-0.55, 0.55].into_iter().enumerate() {
        let [x, y] = site.point(side * site.width, -0.94);
        let size = [0.11 * site.width, SLOT + 0.04, 0.27];
        let seed = site.seed ^ (0x53 + i as u32);
        ledge(mesh, [x, site.height - 0.02, y], size, turn, rock, seed);
    }
    // And what broke off lies at its foot, out of the way of the water.
    for i in 0..9u32 {
        let away = if i % 2 == 0 { -1. } else { 1. };
        let size = rng.range(0.10, 0.30);
        let side = away * (0.62 * site.width + rng.range(0., 0.7));
        let [x, y] = site.point(side, rng.range(-0.3, 0.5));
        if let Some((high, _)) = terrain.surface(x, y) {
            let half = [size, size * 0.7, size * 0.8];
            let center = [x, high + 0.3 * size, y];
            let seed = grid::hash32(site.seed ^ (0x900 + i));
            stone(mesh, center, half, 0.05, 7, rock, seed);
        }
    }
}

/// How wet the falling water keeps the rock there, up to 1. Less than half of it goes
/// with the number of the rock (`strata::code`) to masonry.wgsl.
#[cfg(target_arch = "wasm32")]
pub(crate) fn splashed(site: FallSite, [x, high, y]: [f32; 3]) -> f32 {
    let from = [x - site.lip[0], y - site.lip[1]];
    let along = |way: [f32; 2]| from[0] * way[0] + from[1] * way[1];
    let beside = (along(site.cross()).abs() - 0.5 * site.width).max(0.);
    let behind = (-0.3 - along(site.forward)).max(0.);
    let low = ((site.height - high) / site.drop()).clamp(0., 1.);
    (1.2 - beside.hypot(behind) / (0.3 + 0.9 * low)).clamp(0., 1.)
}
