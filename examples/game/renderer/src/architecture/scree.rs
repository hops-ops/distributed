//! Loose stone: blocks fallen from the crags and round cobbles in the
//! streams. All of it is low enough to step over.
use super::*;
use distributed_game_world::architecture::geology::stone;
use game_sim::mobpit::{
    drainage::survey,
    upland::{Rock, Upland},
};

pub(super) fn scatter(
    mesh: &mut Architecture,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    upland: &Upland,
    plan: &SettlementPlan,
    footings: &mut roads::Footings,
) {
    let key = grid::mix(ctx.seed, 15607, ctx.x, ctx.y);
    let palette = Palette::for_region(region(layout.biome));
    for i in 0..if upland.level() { 2200 } else { 900u32 } {
        let id = grid::hash32(key ^ i.wrapping_mul(0x9e37_79b9));
        let roll = |k: u32| grid::unit(grid::hash32(id ^ k));
        let [x, y] = [1, 2].map(|k| (roll(k) - 0.5) * (2. * HALF - 1.6));
        if crate::habitat::reserved(layout, x, y) || plan.roads.covers([x, y]) {
            continue;
        }
        // Water that comes down washes the bed there clean.
        if plan
            .fall
            .is_some_and(|f| (x - f.pool[0]).hypot(y - f.pool[1]) < f.width)
        {
            continue;
        }
        let Some((ground, slope)) = terrain.surface(x, y) else {
            continue;
        };
        if slope[0].hypot(slope[1]) > 0.95 {
            continue;
        }
        let small = roll(3) * roll(3);
        // On a mountain, what falls gathers at the foot of the rock.
        let near = |r: f32| {
            (0..6).any(|k| {
                let (s, c) = (k as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
                upland.crag(x + r * c, y + r * s) > 1.
            })
        };
        let (size, worn, share) = if !upland.level() {
            let share = if near(1.8) {
                0.55
            } else if near(4.5) {
                0.22
            } else {
                0.05
            };
            // Granite rots into round boulders, the others break into shards.
            let worn = match upland.rock(x, y) {
                Rock::Granite => 0.55 + 0.35 * roll(5),
                _ => 0.08,
            };
            (0.10 + 0.34 * small, worn, share)
        } else {
            let depth = crate::hydrology::water_depth(ground);
            let water = survey(ctx.seed, (ctx.x, ctx.y), x, y);
            if !(-0.16..0.55).contains(&depth) || water.sea > 0.2 {
                continue;
            }
            // Fast water keeps its bed clear of mud.
            let share = 0.18 + 0.8 * water.flow.abs().min(1.);
            // It carries off the small ones.
            let size = 0.09 + (0.26 + 0.24 * water.flow.abs().min(1.)) * small;
            (size, 0.72 + 0.28 * roll(5), share)
        };
        if roll(4) > share {
            continue;
        }
        let half = [
            size,
            size * (0.42 + 0.32 * roll(6)),
            size * (0.68 + 0.3 * roll(7)),
        ];
        let color = tint(palette.rock, 0.8 + 0.5 * roll(8));
        let center = [x, ground + half[1] * 0.35, y];
        let start = mesh.indices.len();
        stone(
            mesh,
            center,
            half,
            worn,
            if size > 0.22 { 6 } else { 4 },
            color,
            id,
        );
        footings.stone(start..mesh.indices.len(), [x, y]);
    }
}

/// Fresh fracture faces catch the sun along a torn bank. Seat each
/// clast on the current triangle, independently of the permanent stone.
pub(crate) fn fragments(
    ctx: &PitRoomContext,
    biome: u8,
    terrain: &RoomTerrain,
    cuts: &game_sim::mobpit::earth::Excavation,
    footings: &roads::Footings,
) -> Architecture {
    let mut mesh = Architecture::default();
    let key = grid::mix(ctx.seed, 15607, ctx.x, ctx.y);
    let palette = Palette::for_region(region(biome));
    footings.shards(&mut mesh, terrain, &palette, key);
    for (i, [x, y], depth) in cuts.posts() {
        let id = grid::hash32(key ^ (i as u32).wrapping_mul(0x85eb_ca6b));
        let roll = |salt| grid::unit(grid::hash32(id ^ salt));
        if roll(1) > if depth < 0.65 { 0.38 } else { 0.14 } {
            continue;
        }
        let [x, y] = [x + (roll(2) - 0.5) * 0.42, y + (roll(3) - 0.5) * 0.42];
        let Some((ground, _)) = terrain.surface(x, y) else {
            continue;
        };
        let size = 0.045 + 0.135 * roll(4).powi(3);
        let half = [
            size,
            size * (0.39 + 0.44 * roll(5)),
            size * (0.54 + 0.4 * roll(6)),
        ];
        let color = blend([0.34, 0.216, 0.123], palette.rock, roll(7));
        // Fresh chips are angular. A broken five-sided rim and two
        // fracture points give ten hard faces without fitting the weathered
        // stone planes again for every chip from every earlier blast.
        let (sin, cos) = (roll(8) * std::f32::consts::TAU).sin_cos();
        let at = |a: f32, b: f32, h: f32| {
            let (dx, dz) = (a * half[0], b * half[2]);
            [
                x + cos * dx - sin * dz,
                ground + h * half[1],
                y + sin * dx + cos * dz,
            ]
        };
        let rim = std::array::from_fn::<_, 5, _>(|k| {
            let salt = 9 + k as u32 * 3;
            let turn = (k as f32 + 0.31 * roll(salt)) * std::f32::consts::TAU / 5.;
            let r = 0.61 + 0.39 * roll(salt + 1);
            at(turn.cos() * r, turn.sin() * r, 0.44 * roll(salt + 2) - 0.05)
        });
        let high = at(roll(24) * 0.64 - 0.32, 0.19, 1.12);
        let low = at(0., 0., -0.88);
        for (k, &a) in rim.iter().enumerate() {
            let b = rim[(k + 1) % rim.len()];
            mesh.face_as(
                &[a, high, b],
                tint(color, 0.81 + 0.35 * roll(26 + k as u32)),
                Surface::Rock,
            );
            mesh.face_as(&[a, b, low], tint(color, 0.73), Surface::Rock);
        }
    }
    mesh
}
