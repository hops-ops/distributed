//! Shared boundary treatments come from the signed edge and corner lattice.
//! Survey the adjoining land and water, independent of the resident room,
//! selected material, building reference, season or camera position.
use super::*;
use game_sim::mobpit::{drainage::survey, ROOM_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Treatment {
    Civic,
    Rural,
    Rock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub seed: u32,
    pub biome: u8,
    pub sea: f32,
    pub wet: f32,
    pub treatment: Treatment,
}

fn climate(ctx: &PitRoomContext, owner: (i32, i32), point: [f32; 2]) -> (f32, f32, u8) {
    let local = point.map(|p| (p + HALF) * grid::CELL / ROOM_SIZE);
    let elevation = grid::height(ctx.seed, owner, (local[0], local[1]));
    let moisture = grid::moisture(ctx.seed, owner, (local[0], local[1]));
    (elevation, moisture, grid::biome_of(elevation, moisture))
}

fn treatment(seed: u32, biome: u8, height: f32, moisture: f32, sea: f32, wet: f32) -> Treatment {
    let roll = grid::unit(grid::hash32(seed ^ 8921));
    // High exposed ridges, wetlands and deep woodland carry fractured
    // stone. Dry village and pastoral land retains a human-scale wall.
    let wild = match biome {
        0 => 0.72,
        1 => 0.16,
        2 => 0.55,
        _ => 0.12,
    } + 0.23 * wet
        + 0.15 * ((height - 0.62) / 0.26).clamp(0., 1.)
        + 0.10 * ((moisture - 0.60) / 0.30).clamp(0., 1.);
    if sea > 0.28 {
        if sea < 0.9 && roll > 0.93 {
            Treatment::Rural
        } else {
            Treatment::Rock
        }
    } else if roll < wild.min(0.96) {
        Treatment::Rock
    } else if matches!(biome, 1 | 3) && wet < 0.55 && roll > 0.83 {
        Treatment::Civic
    } else {
        Treatment::Rural
    }
}

pub(super) fn span(ctx: &PitRoomContext, piece: &WallPiece) -> Option<Span> {
    let frame = WallFrame::new(piece);
    if frame.length <= 1. {
        return None;
    }
    let along = if frame.along_x { piece.x } else { piece.y } as f32;
    let edge = if frame.along_x { piece.y } else { piece.x };
    let owner = if frame.along_x {
        (ctx.x, ctx.y.wrapping_sub(i32::from(edge < 0.)))
    } else {
        (ctx.x.wrapping_sub(i32::from(edge < 0.)), ctx.y)
    };
    let salt = 7231 + u32::from(frame.along_x) * 2 + u32::from(along > 0.);
    let seed = grid::mix(ctx.seed, salt, owner.0, owner.1);
    let on_edge = |u, v| if frame.along_x { [u, v] } else { [v, u] };
    let (height, moisture, biome) = climate(ctx, owner, on_edge(along, HALF));
    let next = if frame.along_x {
        (owner.0, owner.1.wrapping_add(1))
    } else {
        (owner.0.wrapping_add(1), owner.1)
    };
    let mut sea = 0.;
    let mut wet = 0.;
    // Survey the banks on both sides of the artificial wall foundation.
    // Coordinates and arithmetic are identical for the opposite owner.
    for dt in [-0.42, -0.21, 0., 0.21, 0.42] {
        let u = along + frame.length * dt;
        for (cell, across) in [(owner, HALF - 1.8), (next, -HALF + 1.8)] {
            let [x, y] = on_edge(u, across);
            let water = survey(ctx.seed, cell, x, y);
            sea += water.sea * 0.1;
            wet += ((water.depth + 0.05) * 4.).clamp(0., 1.) * 0.1;
        }
    }
    Some(Span {
        seed,
        biome,
        sea,
        wet,
        treatment: treatment(seed, biome, height, moisture, sea, wet),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GateKind {
    Arch,
    Lintel,
}

pub(super) fn gate(ctx: &PitRoomContext, edge: u8) -> Option<(Point, f32, u8, GateKind)> {
    let out = HALF + WALL_THICKNESS * 0.5;
    let (owner, center, horizontal, salt) = match edge {
        1 => ((ctx.x, ctx.y), [out, 0., 0.], false, 7220),
        2 => ((ctx.x.wrapping_sub(1), ctx.y), [-out, 0., 0.], false, 7220),
        4 => ((ctx.x, ctx.y), [0., 0., out], true, 7221),
        8 => ((ctx.x, ctx.y.wrapping_sub(1)), [0., 0., -out], true, 7221),
        _ => return None,
    };
    let key = grid::mix(ctx.seed, salt, owner.0, owner.1);
    let on_edge = |along| {
        if horizontal {
            [along, HALF]
        } else {
            [HALF, along]
        }
    };
    let (_, _, biome) = climate(ctx, owner, on_edge(0.));
    let mut river: f32 = 0.;
    let mut sea: f32 = 0.;
    let mut dry = 0;
    let neighbor = if horizontal {
        (owner.0, owner.1.wrapping_add(1))
    } else {
        (owner.0.wrapping_add(1), owner.1)
    };
    for along in [-2.2, 0., 2.2] {
        for (cell, across) in [(owner, HALF - 2.), (owner, HALF), (neighbor, -HALF + 2.)] {
            let [x, y] = if horizontal {
                [along, across]
            } else {
                [across, along]
            };
            let water = survey(ctx.seed, cell, x, y);
            river = river.max(water.flow);
            sea = sea.max(water.sea);
            dry += usize::from(water.depth < 0.);
        }
    }
    // A framed river prospect is a regional landmark in its own right.
    // Deep marine openings and wild ridges otherwise stay mostly bare.
    let roll = grid::unit(grid::hash32(key ^ 151));
    let kind = if river > 0.38 && sea < 0.38 {
        GateKind::Arch
    } else if sea > 0.38 {
        (roll < 0.10).then_some(GateKind::Arch)?
    } else if dry >= 6 && matches!(biome, 1 | 3) {
        if roll < 0.24 {
            GateKind::Arch
        } else if roll < 0.52 {
            GateKind::Lintel
        } else {
            return None;
        }
    } else if roll < 0.09 {
        GateKind::Arch
    } else if roll < 0.22 {
        GateKind::Lintel
    } else {
        return None;
    };
    Some((center, if horizontal { 0. } else { FRAC_PI_2 }, biome, kind))
}

/// Low, massive rural gate with a weathered stone lintel. Its decorative
/// superstructure crosses the opening only at the original 3.9 m spring.
pub(super) fn lintel(mesh: &mut Architecture, center: Point, angle: f32, biome: u8) {
    let frame = WallFrame {
        origin: center,
        along_x: angle == 0.,
        length: 2. * (DOOR_HALF + 0.46),
        depth: WALL_THICKNESS,
    };
    let stone = Palette::for_region(region(biome)).stone;
    for sign in [-1., 1.] {
        let x = sign * (DOOR_HALF + 0.23);
        for i in 0..6 {
            frame.block(
                mesh,
                [x, 1.59 + i as f32 * 0.38, 0.],
                [0.46, 0.375, WALL_THICKNESS],
                tint(stone, 0.78 + (i % 3) as f32 * 0.08),
                0.018,
            );
        }
        frame.block(
            mesh,
            [x, 3.87, 0.],
            [0.46, 0.29, WALL_THICKNESS],
            tint(stone, 0.86),
            0.018,
        );
    }
    // Three massive joints with a continuous backing and capping course.
    // Lower faces stay above the entire clear passage.
    frame.block(
        mesh,
        [0., 3.9, 0.],
        [frame.length, 0.43, WALL_THICKNESS - 0.018],
        tint(stone, 0.68),
        0.012,
    );
    for i in 0..3 {
        let width = frame.length / 3.;
        frame.block(
            mesh,
            [(i as f32 - 1.) * width, 3.91, 0.],
            [width - 0.018, 0.42, WALL_THICKNESS],
            tint(stone, 0.90 + i as f32 * 0.04),
            0.015,
        );
    }
    frame.block(
        mesh,
        [0., 4.33, 0.],
        [frame.length, 0.19, WALL_THICKNESS],
        tint(stone, 1.04),
        0.021,
    );
}

/// A square corner consists of four disjoint quadrant meshes. Their
/// shared edge coordinates and rock profile use the same southwest key.
fn corner_style(ctx: &PitRoomContext, piece: &WallPiece) -> Span {
    let owner = (
        ctx.x.wrapping_sub(i32::from(piece.x < 0.)),
        ctx.y.wrapping_sub(i32::from(piece.y < 0.)),
    );
    let seed = grid::mix(ctx.seed, 7229, owner.0, owner.1);
    let (height, moisture, biome) = climate(ctx, owner, [HALF; 2]);
    let water = survey(ctx.seed, owner, HALF, HALF);
    let wet = ((water.depth + 0.05) * 4.).clamp(0., 1.);
    Span {
        seed,
        biome,
        sea: water.sea,
        wet,
        treatment: treatment(seed, biome, height, moisture, water.sea, wet),
    }
}

pub(super) fn post(
    ctx: &PitRoomContext,
    piece: &WallPiece,
    mesh: &mut Architecture,
    mut finish: impl FnMut(std::ops::Range<usize>, u8),
) {
    let style = corner_style(ctx, piece);
    let palette = Palette::for_region(region(style.biome));
    let frame = WallFrame::new(piece);
    let first = mesh.materials.len();
    match style.treatment {
        Treatment::Civic => frame.post(mesh, &palette),
        Treatment::Rural => {
            let d = frame.depth;
            frame.block(
                mesh,
                [0., BASIN.level(), 0.],
                [d, 0.29 - BASIN.level(), d],
                tint(palette.stone, 0.71),
                0.008,
            );
            for i in 0..4 {
                frame.block(
                    mesh,
                    [0., 0.29 + i as f32 * 0.28, 0.],
                    [d, 0.28, d],
                    tint(palette.stone, 0.78 + i as f32 * 0.055),
                    0.006,
                );
            }
            frame.block(
                mesh,
                [0., 1.41, 0.],
                [d, 0.19, d],
                tint(palette.stone, 1.04),
                0.012,
            );
        }
        Treatment::Rock => {
            let mut rng = Random::new(style.seed ^ 2932);
            // Each owned quarter projects outside its room's two edges.
            let [sx, sz] = [(piece.x as f32).signum(), (piece.y as f32).signum()];
            let corner = [sx * HALF, sz * HALF];
            let ring = |y, r: f32, inset: f32| {
                let mut points = [
                    [corner[0], y, corner[1]],
                    [corner[0] + sx * r, y, corner[1]],
                    [
                        corner[0] + sx * (r - inset),
                        y,
                        corner[1] + sz * (r - inset),
                    ],
                    [corner[0], y, corner[1] + sz * r],
                ];
                if sx * sz < 0. {
                    points.reverse();
                }
                points
            };
            let stone = blend(palette.rock, palette.stone, 0.36);
            let heights = [
                BASIN.level() - 0.27,
                -0.08,
                0.32,
                0.61,
                1.04,
                1.34,
                WALL_HEIGHT,
            ];
            let mut prior = ring(heights[0], WALL_THICKNESS, 0.012);
            for i in 1..heights.len() {
                let inset = if i + 1 == heights.len() {
                    0.
                } else {
                    rng.range(0.025, 0.082)
                };
                let next = ring(heights[i], WALL_THICKNESS, inset);
                let pigment = blend(
                    tint(stone, rng.range(0.72, 1.08)),
                    palette.moss,
                    if i < 3 { 0.18 * style.wet } else { 0.07 },
                );
                mesh.join_as(&prior, &next, pigment, Surface::Rock);
                prior = next;
            }
            mesh.top_as(&prior, tint(stone, 1.06), Surface::Rock);
        }
    }
    finish(first..mesh.materials.len(), style.biome);
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn wet_and_wild_edges_choose_more_rock_than_civic_land() {
        let mut counts = [[0usize; 3]; 3];
        for seed in 0..512 {
            for (i, inputs) in [
                (3, 0.38, 0.5, 0., 0.),
                (0, 0.82, 0.52, 0., 0.11),
                (2, 0.42, 0.81, 0., 0.85),
            ]
            .into_iter()
            .enumerate()
            {
                let (biome, h, m, sea, wet) = inputs;
                let style = treatment(seed, biome, h, m, sea, wet);
                let slot = match style {
                    Treatment::Civic => 0,
                    Treatment::Rural => 1,
                    Treatment::Rock => 2,
                };
                counts[i][slot] += 1;
            }
        }
        assert!(counts[0][0] > 10 && counts[0][1] > 180);
        assert!(counts[1][2] > counts[0][2] * 2, "{counts:?}");
        assert!(counts[2][2] > counts[0][2] * 2, "{counts:?}");
        // A river that approaches the passage at an angle still earns its
        // view through the gateway. Meadow Ford is a representative site.
        let ford = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 22,
            y: -16,
        };
        assert_eq!(gate(&ford, 4).map(|g| g.3), Some(GateKind::Arch));
    }

    #[test]
    fn all_four_signed_corner_owners_agree_and_preserve_their_quarters() {
        for seed in [0, DEFAULT_SEED, 0x17d1_2fe9] {
            for (x, y) in [(-22, -7), (-1, 0), (0, 0), (22, -16), (i32::MAX, i32::MIN)] {
                let mut expected = None;
                for dx in 0..=1 {
                    for dy in 0..=1 {
                        let ctx = PitRoomContext {
                            seed,
                            x: x.wrapping_add(dx),
                            y: y.wrapping_add(dy),
                        };
                        let sign = |d| if d == 0 { 1. } else { -1. };
                        let piece = wall_pieces(15)
                            .into_iter()
                            .find(|p| p.x.signum() == sign(dx) && p.y.signum() == sign(dy))
                            .unwrap();
                        let style = corner_style(&ctx, &piece);
                        assert_eq!(style, *expected.get_or_insert(style));
                        let mut mesh = Architecture::default();
                        post(&ctx, &piece, &mut mesh, |_, biome| {
                            assert_eq!(biome, style.biome)
                        });
                        assert!(mesh.indices.len() < 1200);
                        let points = mesh.positions.as_chunks::<3>().0;
                        for p in points {
                            assert!((p[0] - piece.x as f32).abs() <= WALL_THICKNESS * 0.5 + 0.001);
                            assert!((p[2] - piece.y as f32).abs() <= WALL_THICKNESS * 0.5 + 0.001);
                            assert!(p[1].is_finite() && p[1] <= WALL_HEIGHT + 1e-5);
                        }
                        assert!(points.iter().any(|p| (p[1] - WALL_HEIGHT).abs() < 1e-5));
                    }
                }
            }
        }
    }

    #[test]
    fn unornamented_lintel_preserves_full_passage_and_wall_thickness() {
        for biome in 0..4 {
            for angle in [0., FRAC_PI_2] {
                let mut mesh = Architecture::default();
                lintel(&mut mesh, [0.; 3], angle, biome);
                for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
                    let (along, depth) = if angle == 0. { (x, z) } else { (z, x) };
                    assert!(along.abs() <= DOOR_HALF + 0.46 + 0.001);
                    assert!(depth.abs() <= WALL_THICKNESS * 0.5 + 0.001);
                    if along.abs() < DOOR_HALF - 0.001 {
                        assert!(y >= 3.9 - 1e-5);
                    }
                }
            }
        }
    }
}
