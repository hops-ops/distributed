//! Irregular strandline communities rooted on the real flooded aprons.
use super::{site, water_depth};
use distributed_game_world::{
    botany::{self, Root, Species, Strand},
    ecology::MAX_RISE,
    variation,
};
use game_sim::{
    grid,
    mobpit::{drainage, PitRoomContext, PitRoomLayout, RoomTerrain},
};
use std::f32::consts::TAU;

const MAX_ROOTS: usize = 144;

fn sample(terrain: &RoomTerrain, x: f32, z: f32) -> Option<(f32, [f32; 2])> {
    let (h, slope) = terrain.surface(x, z)?;
    let above = -water_depth(h);
    if !(-0.035..=0.83).contains(&above) || slope[0].hypot(slope[1]) > 0.78 {
        return None;
    }
    Some((h, slope))
}

fn guild(biome: u8, low: bool, key: u32) -> Species {
    use Species::*;
    let members: &[Species] = if low {
        &[Rush, Sedge, Rush, Reeds]
    } else {
        match biome {
            0 => &[Stonecrop, Sedge, Painterly, Yarrow, Rush],
            1 => &[Hay, Stonecrop, Painterly, Yarrow, Meadow],
            2 => &[Sedge, Stonecrop, WallFern, Rush, Painterly],
            _ => &[Meadow, Sedge, Yarrow, Rush, WhiteClover],
        }
    };
    members[key as usize % members.len()]
}

/// Survey wet, isolated banks near actual raised foundations. A few coherent
/// patches occupy only part of each apron, with a broad bare walking lane.
/// The number of candidates is independent of the terrain resolution.
pub(super) fn append(
    stand: &mut Vec<Root>,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    occupied: impl Fn(f32, f32) -> bool,
) {
    let initial = stand.len();
    let room_seed = grid::mix(ctx.seed, 0x462a, ctx.x, ctx.y);
    // Raised boxes and wedges reserve the same circumscribed clearance
    // as the terrain survey. Zero-height platforms cross holes and have no
    // shoreline community of their own. Distinct salts retain stable keys
    // if an unrelated kind of foundation is added to this room.
    let rectangle = |x0: f32, y0: f32, x1: f32, y1: f32, salt| {
        let hx = (x1 - x0) * 0.5;
        let hy = (y1 - y0) * 0.5;
        ([x0 + hx, y0 + hy], hx.hypot(hy) + 0.25, salt)
    };
    let aprons = layout
        .platforms
        .iter()
        .filter(|p| p.height > 0.)
        .map(|p| rectangle(p.x0, p.y0, p.x1, p.y1, 0x84a3))
        .chain(
            layout
                .ramps
                .iter()
                .filter(|r| r.height > 0.)
                .map(|r| rectangle(r.x0, r.y0, r.x1, r.y1, 0x9472)),
        )
        .chain(layout.obstacles.iter().map(|o| ([o.x, o.y], o.r, 0)));
    for ([cx, cz], radius, salt) in aprons {
        let key = botany::cell_seed(
            room_seed ^ salt,
            (cx * 100.).round() as i32,
            (cz * 100.).round() as i32,
        );
        let r = |salt| grid::unit(variation(key ^ salt));
        let start = TAU * r(0xa5);
        let wet = (0..8)
            .filter(|&i| {
                let angle = start + TAU * i as f32 / 8.;
                let reach = radius + 3.5;
                let point = [cx + reach * angle.cos(), cz + reach * angle.sin()];
                terrain
                    .surface(point[0], point[1])
                    .is_some_and(|(h, _)| water_depth(h) > 0.16)
            })
            .count();
        if wet < 3 || drainage::survey(ctx.seed, (ctx.x, ctx.y), cx, cz).sea < 0.25 {
            continue;
        }
        // Two or three asymmetric clusters rather than a planted ring.
        let groups = if wet > 5 && r(0x812) > 0.46 { 3 } else { 2 };
        for group in 0..groups {
            let group_seed = variation(key ^ ((group as u32 + 1) * 0x7a53));
            let chance = |salt| grid::unit(variation(group_seed ^ salt));
            let angle = start + group as f32 * 1.98 + chance(0x291) * 0.75;
            let (sin, cos) = angle.sin_cos();
            let target = 0.18 + 0.34 * chance(0x81);
            // Find a usable sloping shoulder rather than assuming a round
            // sand rim. The outer apron may extend farther on one aspect.
            let center = (0..7)
                .filter_map(|i| {
                    let d = radius + 0.80 + i as f32 * 0.32;
                    let x = cx + d * cos;
                    let z = cz + d * sin;
                    let (h, _) = sample(terrain, x, z)?;
                    let score = (-water_depth(h) - target).abs();
                    (!occupied(x, z)).then_some(([x, z], score))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(p, _)| p);
            let Some(center) = center else { continue };
            let rockier = layout.biome == 0 || chance(0x123) < 0.30;
            for i in 0..7 {
                if stand.len() - initial == MAX_ROOTS {
                    return;
                }
                let seed = variation(group_seed ^ ((i + 1) * 0x921d));
                let pick = |salt| grid::unit(variation(seed ^ salt));
                let along = (i as f32 - 3.) * 0.24 + (pick(0x912) - 0.5) * 0.21;
                let across = (pick(0x679) - 0.5) * 0.79;
                let x = center[0] - sin * along + cos * across;
                let z = center[1] + cos * along + sin * across;
                let Some((h, slope)) = sample(terrain, x, z) else {
                    continue;
                };
                let above = -water_depth(h);
                let clear = |radius: f32| {
                    [
                        [0., 0.],
                        [radius, 0.],
                        [-radius, 0.],
                        [0., radius],
                        [0., -radius],
                    ]
                    .into_iter()
                    .all(|[dx, dz]| {
                        !occupied(x + dx, z + dz) && terrain.surface(x + dx, z + dz).is_some()
                    })
                };
                if site(ctx, x, z).wear > 0.45 || !clear(0.24) {
                    continue;
                }
                let position = [x, h, z];
                let mut root = if i == 0 && chance(0x316) < 0.50 && above > 0.09 {
                    // Short timber parallel to the local bank, anchored in
                    // the bed. Check the tip and fork against its real grade.
                    let length = 0.44 + 0.20 * pick(0x617);
                    let yaw = angle + TAU * 0.25 + (pick(0x54) - 0.5) * 0.30;
                    let (s, c) = yaw.sin_cos();
                    let supported =
                        [[-0.5, 0.], [0.5, 0.], [0.2, 0.38]]
                            .into_iter()
                            .all(|[a, b]| {
                                let dx = length * (a * c - b * s);
                                let dz = length * (a * s + b * c);
                                !occupied(x + dx, z + dz)
                                    && terrain.surface(x + dx, z + dz).is_some_and(|(actual, _)| {
                                        (actual - h - slope[0] * dx - slope[1] * dz).abs() < 0.036
                                    })
                            });
                    if !supported || !clear(length * 0.56) {
                        continue;
                    }
                    let mut root = Root::driftwood(position, length, seed).unwrap();
                    root.yaw = yaw;
                    root
                } else if (rockier && i < 3) || pick(0x326) < 0.16 {
                    let radius = 0.10 + 0.19 * pick(0x723);
                    if !clear(radius) {
                        continue;
                    }
                    Root::shale(position, radius, seed).unwrap()
                } else {
                    let low = above < MAX_RISE + 0.06;
                    let species = guild(layout.biome, low, group_seed ^ (i / 3));
                    let mut root = Root::new(species, position, seed);
                    root.height = if low { 0.28 } else { 0.20 } + 0.26 * pick(0x71);
                    root.state.maturity = 0.46 + 0.35 * pick(0x411);
                    root.exposure = 0.88;
                    root.vigor = 0.59 + 0.28 * pick(0x954);
                    root
                };
                if root.strand.is_none() {
                    root.strand = Some(Strand::Fringe);
                }
                root.water_depth = water_depth(h);
                root.slope = slope;
                root.undergrowth = root.strand != Some(Strand::Driftwood);
                stand.push(root);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habitat::reserved;
    use distributed_game_world::botany::{Detail, Mesh};
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn flooded_raised_platforms_have_fringe_outside_the_collision_plane() {
        let mut total = 0;
        for (x, y) in [(6, 8), (8, 6), (6, 9)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mut platforms = layout.clone();
            platforms.obstacles.clear();
            platforms.ramps.clear();
            let mut roots = Vec::new();
            append(&mut roots, &ctx, &platforms, &ground, |x, y| {
                reserved(&layout, x, y)
            });
            assert!(roots.iter().all(|root| {
                let [x, h, y] = root.position;
                ground.surface(x, y).unwrap().0 == h
                    && platforms.platforms.iter().all(|p| {
                        x < p.x0 - 0.5 || x > p.x1 + 0.5 || y < p.y0 - 0.5 || y > p.y1 + 0.5
                    })
            }));
            assert!(roots.len() <= MAX_ROOTS);
            total += roots.len();
            eprintln!("pit.{x}.{y}: {} raised-platform fringe roots", roots.len());
            for p in &mut platforms.platforms {
                p.height = 0.;
            }
            let mut stepping_stones = Vec::new();
            append(&mut stepping_stones, &ctx, &platforms, &ground, |x, y| {
                reserved(&layout, x, y)
            });
            assert!(stepping_stones.is_empty());
        }
        assert!(total >= 12, "{total} raised-platform roots");
    }

    #[test]
    fn islands_have_bounded_seeded_fringe_on_the_real_bank() {
        let mut total = 0;
        for (x, y) in [(6, 8), (6, 9), (8, 6), (6, 11), (-7, -12), (-6, -7), (0, 0)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let terrain = terrain(&ctx);
            let mut roots = Vec::new();
            append(&mut roots, &ctx, &layout, &terrain, |x, y| {
                reserved(&layout, x, y)
            });
            let mut again = Vec::new();
            append(&mut again, &ctx, &layout, &terrain, |x, y| {
                reserved(&layout, x, y)
            });
            assert_eq!(roots, again);
            assert!(roots.len() <= MAX_ROOTS);
            assert!(roots.iter().all(|root| {
                let [x, h, y] = root.position;
                !reserved(&layout, x, y) && sample(&terrain, x, y).unwrap().0 == h
            }));
            let near = Mesh::grow_detail(&roots, Detail::Near);
            let far = Mesh::grow_detail(&roots, Detail::Far);
            assert!(
                near.triangle_count() <= 12_000 && far.triangle_count() <= near.triangle_count()
            );
            eprintln!(
                "pit.{x}.{y}: {} fringe roots, {} near / {} far triangles",
                roots.len(),
                near.triangle_count(),
                far.triangle_count()
            );
            if matches!((x, y), (6, 8) | (8, 6)) {
                assert!(roots.len() >= 10);
            } else if (x, y) == (6, 9) {
                assert!(drainage::offshore_room(DEFAULT_SEED, (x, y)));
                assert!(roots.is_empty());
            }
            total += roots.len();
        }
        assert!(total >= 12, "{total} coastal roots");
    }
}
