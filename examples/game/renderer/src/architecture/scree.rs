//! Loose stone: blocks fallen from the crags and round cobbles in the
//! streams. All of it is low enough to step over.
use super::*;
use distributed_game_world::architecture::geology::stone;
use game_sim::mobpit::{
    drainage::survey,
    upland::{Rock, Upland},
};
use glam::Vec3;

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
    for i in 0..2200u32 {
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
        let (size, worn, share) = if !upland.level() {
            // On a mountain, what falls gathers at the foot of the rock. The big ones
            // roll farthest.
            let much = upland.rubble(x, y);
            let share = 0.02 + 0.8 * much;
            // Granite rots into round boulders, the others break into shards.
            let worn = match upland.rock(x, y) {
                Rock::Granite => 0.55 + 0.35 * roll(5),
                _ => 0.08,
            };
            (0.07 + (0.40 - 0.18 * much) * small, worn, share)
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
            match upland.level() {
                true => (2. + 15. * size).max(4.) as usize,
                false if size > 0.22 => 6,
                false => 4,
            },
            color,
            id,
        );
        footings.point(start..mesh.indices.len(), [x, y]);
    }
}

/// A lens of rock split across a bed. Place the long edge along the
/// contour and bury the whole back rim in the supporting triangle's
/// plane. A small flat fracture catches light even on a vertical bank.
fn outcrop(
    mesh: &mut Architecture,
    at: Point,
    [sx, sy]: [f32; 2],
    color: Color,
    roll: impl Fn(u32) -> f32,
) {
    let p = Vec3::from(at);
    let n = Vec3::new(-sx, 1., -sy).normalize();
    let strike = Vec3::new(sy, 0., -sx).normalize();
    let dip = strike.cross(n);
    let half = 0.12 + 0.20 * roll(4);
    let rise = half * (0.27 + 0.39 * roll(5));
    let depth = half * (0.19 + 0.26 * roll(6));
    let tilt = 0.34 * (roll(8) - 0.5);
    let edge = std::array::from_fn::<_, 6, _>(|k| {
        let salt = 9 + 2 * k as u32;
        let angle = (k as f32 + 0.21 * roll(salt)) * std::f32::consts::TAU / 6.;
        let (b, a) = angle.sin_cos();
        let r = 0.85 + 0.15 * roll(salt + 1);
        strike * (a * r * half) + dip * ((b + tilt * a) * r * rise)
    });
    let back = edge.map(|v| (p + v - n * depth).to_array());
    let crown = 0.57 + 0.21 * roll(21);
    let offset = 0.18 * (roll(22) - 0.5) * half;
    let face = edge.map(|v| {
        (p + v * crown + strike * offset + n * depth * (0.86 + 0.21 * v.dot(strike) / half))
            .to_array()
    });
    mesh.join_as(&back, &face, tint(color, 0.72), Surface::Rock);
    mesh.top_as(&face, color, Surface::Rock);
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
        // Only one owner dresses the posts on a shared edge.
        if !(-HALF..HALF).contains(&x) || !(-HALF..HALF).contains(&y) {
            continue;
        }
        let id = grid::hash32(key ^ (i as u32).wrapping_mul(0x85eb_ca6b));
        let roll = |salt| grid::unit(grid::hash32(id ^ salt));
        let [x, y] = [x + (roll(2) - 0.5) * 0.46, y + (roll(3) - 0.5) * 0.46];
        let Some((ground, [sx, sy])) = terrain.surface(x, y) else {
            continue;
        };
        // The exposed ends of stone beds are long along the bank and
        // still buried at the back. Only loose chips reach the floor.
        let seam = sx.hypot(sy) > 1.35;
        let chance = if seam {
            0.67
        } else if depth < 0.65 {
            0.38
        } else {
            0.21
        };
        if roll(1) > chance {
            continue;
        }
        let mut color = blend([0.29, 0.174, 0.098], palette.rock, roll(7));
        if cuts.roof_at(&terrain.heights, [x, y]).is_some() {
            color = tint(color, 0.54);
        }
        if seam {
            outcrop(&mut mesh, [x, ground, y], [sx, sy], color, roll);
            continue;
        }
        let size = 0.05 + 0.12 * roll(4).powi(3);
        let half = [
            size,
            size * (0.39 + 0.44 * roll(5)),
            size * (0.54 + 0.4 * roll(6)),
        ];
        // Fresh chips are angular. A broken five-sided rim and two
        // fracture points give ten hard faces without fitting the weathered
        // stone planes again for every chip from every earlier blast.
        let angle = roll(8) * std::f32::consts::TAU;
        let (sin, cos) = angle.sin_cos();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steep_banks_hold_a_flat_fracture_with_its_back_buried() {
        for (seed, slope @ [sx, sy]) in [[1.4, 0.], [-4., 2.], [0., -6.4], [3., 3.]]
            .into_iter()
            .enumerate()
        {
            let mut mesh = Architecture::default();
            let p = Vec3::new(0.75, -1.6, -3.);
            let normal = Vec3::new(-sx, 1., -sy).normalize();
            outcrop(&mut mesh, p.to_array(), slope, [0.2; 3], |salt| {
                grid::unit(grid::hash32(seed as u32 ^ salt))
            });
            let signed = |q| normal.dot(Vec3::from_array(q) - p);
            let points = mesh.positions.as_chunks::<3>().0;
            let (sides, face) = points.split_at(6 * 4);
            for &[a, b, c, d] in sides.as_chunks::<4>().0 {
                assert!(signed(a) < -0.01 && signed(d) < -0.01);
                assert!(signed(b) > 0.01 && signed(c) > 0.01);
            }
            let [a, b, c] = [face[0], face[1], face[2]].map(Vec3::from_array);
            let n = (b - a).cross(c - a).normalize();
            assert!(n.dot(normal) > 0.94);
            assert!(face.iter().all(|&q| n.dot(Vec3::from(q) - a).abs() < 1e-5));
        }
    }
}
