//! Shared boundary treatments come from the signed edge and corner lattice.
//! Survey the adjoining land and water, independent of the resident room,
//! selected material, building reference, season or camera position.
use super::*;
use game_sim::mobpit::{boss_room, drainage::survey, hood_of, open_sides, MAX_ROOM, ROOM_SIZE};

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
    let drawn = |room| game_sim::mobpit::wonders::look(ctx.seed, room).is_some();
    let kind = if drawn(owner) || drawn(neighbor) || (river > 0.38 && sea < 0.38) {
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
    let pier_cap_base = 3.87;
    let beam_base = 3.91;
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
            [x, pier_cap_base, 0.],
            [0.46, beam_base - pier_cap_base, WALL_THICKNESS],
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
            [(i as f32 - 1.) * width, beam_base, 0.],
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
fn corner_owner(ctx: &PitRoomContext, piece: &WallPiece) -> (i32, i32) {
    (
        ctx.x.wrapping_sub(i32::from(piece.x < 0.)),
        ctx.y.wrapping_sub(i32::from(piece.y < 0.)),
    )
}

fn corner_style(ctx: &PitRoomContext, piece: &WallPiece) -> Span {
    let owner = corner_owner(ctx, piece);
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

/// A true isolated corner is shared by four open sea approaches. A corner
/// alongside a wall, near protected combat rooms, or above a dry bank
/// keeps its existing post, including the joints to its masonry spans.
fn isolated_skerry(ctx: &PitRoomContext, piece: &WallPiece, style: Span) -> bool {
    if style.sea < 0.8 {
        return false;
    }
    let (x, y) = corner_owner(ctx, piece);
    let rooms = [
        (x, y),
        (x.wrapping_add(1), y),
        (x, y.wrapping_add(1)),
        (x.wrapping_add(1), y.wrapping_add(1)),
    ];
    if !rooms
        .iter()
        .zip([[17.5, 17.5], [-17.5, 17.5], [17.5, -17.5], [-17.5, -17.5]])
        .all(|(&cell, [u, v])| {
            cell.0.unsigned_abs().max(cell.1.unsigned_abs()) <= MAX_ROOM as u32
                && cell.0.unsigned_abs().saturating_add(cell.1.unsigned_abs()) >= 2
                && boss_room(ctx.seed, hood_of(cell)) != cell
                && survey(ctx.seed, cell, u, v).sea >= 0.8
        })
    {
        return false;
    }
    // These two opposite owners cover all four incident edges, not
    // merely the two edges visible from the current room.
    open_sides(ctx.seed, rooms[0]) & 5 == 5 && open_sides(ctx.seed, rooms[3]) & 10 == 10
}

/// Broken basalt emerges from the corner's shoal. Each owner constructs
/// one quarter of a single seeded radial profile, including the two
/// cardinal section planes, so their edges stitch even at signed cuts.
fn skerry(mesh: &mut Architecture, piece: &WallPiece, seed: u32) {
    // Four exterior vertices per quadrant, with a broad foot and angular
    // facets on the weathered column. The profiles stay inside the exact
    // 0.8 m square collision footprint, and the highest rock reaches 1.6 m.
    const D: [[f32; 2]; 4] = [[1., 0.], [1., 0.43], [0.84, 0.89], [0.42, 1.]];
    let [sx, sz] = [(piece.x as f32).signum(), (piece.y as f32).signum()];
    let quarter = match (sx > 0., sz > 0.) {
        (true, true) => 0,
        (false, true) => 1,
        (false, false) => 2,
        (true, false) => 3,
    };
    let center = [sx * HALF, sz * HALF];
    let noise = |key| grid::unit(grid::hash32(seed ^ key));
    let ray = |index: usize| {
        let [u, v] = D[index % 4];
        match index / 4 % 4 {
            0 => [u, v],
            1 => [-v, u],
            2 => [-u, -v],
            _ => [v, -u],
        }
    };
    let heights = [
        BASIN.level() - 0.35,
        -0.45,
        -0.18,
        0.27,
        0.73,
        1.16,
        1.43,
        WALL_HEIGHT,
    ];
    let width = [1., 0.98, 0.88, 0.98, 0.90, 0.96, 0.86, 0.88];
    let ring = |layer: usize| {
        let mut out = [[center[0], heights[layer], center[1]]; 6];
        for i in 0..=4 {
            let index = (quarter * 4 + i) % 16;
            let [u, v] = ray(index);
            let bend = (noise(0x2111 + index as u32 * 103) - 0.5) * 0.15;
            let fracture = noise(0x47a9 + index as u32 * 149 + layer as u32 * 31);
            let cardinal = index % 4 == 0;
            let radius = if layer == 0 {
                1.
            } else {
                (width[layer] + bend + (fracture - 0.5) * 0.16)
                    .clamp(if cardinal { 0.86 } else { 0.69 }, 1.)
            };
            let height = if layer == 0 {
                heights[layer]
            } else if layer == heights.len() - 1 {
                // The irregular summit has a continuous high spine and
                // several fractured exterior points at the collision top.
                heights[layer]
                    - if index % 4 == 2 {
                        0.
                    } else {
                        0.04 + fracture * 0.12
                    }
            } else {
                heights[layer] + (fracture - 0.5) * 0.13
            };
            out[i + 1] = [
                center[0] + WALL_THICKNESS * u * radius,
                height,
                center[1] + WALL_THICKNESS * v * radius,
            ];
        }
        out
    };
    let rock = blend([0.29, 0.34, 0.37], [0.41, 0.38, 0.33], noise(0x458f) * 0.24);
    let band = [
        tint(rock, 0.50),
        [0.17, 0.23, 0.24],
        tint(rock, 0.72),
        rock,
        tint(rock, 0.92),
        blend(rock, [0.56, 0.56, 0.49], 0.36),
        tint(rock, 1.12),
    ];
    let mut prior = ring(0);
    for (layer, &pigment) in band.iter().enumerate() {
        let next = ring(layer + 1);
        for face in 0..prior.len() {
            let j = (face + 1) % prior.len();
            let i = quarter * 4 + face.saturating_sub(1);
            let shade = 0.79 + 0.34 * noise(0x57fd + i as u32 * 219 + layer as u32 * 57);
            let color = tint(pigment, shade);
            let slab = [prior[face], next[face], next[j], prior[j]];
            // Natural cleavage planes produce irregular, discrete facets.
            mesh.face_as(&slab[..3], color, Surface::Rock);
            mesh.face_as(
                &[slab[0], slab[2], slab[3]],
                tint(color, 1.06),
                Surface::Rock,
            );
        }
        prior = next;
    }
    for i in 1..5 {
        let color = blend(
            tint(rock, 1.20 + 0.14 * noise(0x672a + (quarter * 4 + i) as u32)),
            [0.60, 0.61, 0.48],
            0.15,
        );
        mesh.face_as(&[prior[0], prior[i + 1], prior[i]], color, Surface::Rock);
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
    if isolated_skerry(ctx, piece, style) {
        skerry(mesh, piece, style.seed);
        finish(first..mesh.materials.len(), style.biome);
        return;
    }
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
    fn isolated_offshore_stacks_keep_one_seeded_summit_across_all_four_owners() {
        use std::collections::BTreeSet;
        let quarter_piece = |dx, dy| {
            let sign = |d| if d == 0 { 1. } else { -1. };
            wall_pieces(15)
                .into_iter()
                .find(|p| p.x.signum() == sign(dx) && p.y.signum() == sign(dy))
                .unwrap()
        };
        let base = |x, y| PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        };
        let candidate = (-15..=-9)
            .flat_map(|x| (-14..=-7).map(move |y| base(x, y)))
            .find(|ctx| {
                let p = quarter_piece(0, 0);
                isolated_skerry(ctx, &p, corner_style(ctx, &p))
            })
            .expect("the broad ocean has at least one genuinely isolated marine corner");
        let mut seams = Vec::new();
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let ctx = base(candidate.x + dx, candidate.y + dy);
            let p = quarter_piece(dx, dy);
            let style = corner_style(&ctx, &p);
            assert!(isolated_skerry(&ctx, &p, style), "{ctx:?}");
            let mut mesh = Architecture::default();
            post(&ctx, &p, &mut mesh, |_, _| {});
            assert!(mesh.indices.len() < 300);
            assert!(mesh.materials.iter().all(|s| *s == Surface::Rock));
            let points = mesh.positions.as_chunks::<3>().0;
            assert!(points.iter().any(|p| (p[1] - WALL_HEIGHT).abs() < 1e-5));
            assert!(points.iter().any(|p| p[1] < BASIN.level() - 0.25));
            assert!(points
                .iter()
                .any(|p| p[1] > 1.42 && p[1] < WALL_HEIGHT - 0.03));
            for &[x, y, z] in points {
                assert!((x - p.x as f32).abs() <= WALL_THICKNESS * 0.5 + 0.001);
                assert!((z - p.y as f32).abs() <= WALL_THICKNESS * 0.5 + 0.001);
                assert!(y.is_finite() && y <= WALL_HEIGHT + 1e-5);
            }
            let center = [(p.x as f32).signum() * HALF, (p.y as f32).signum() * HALF];
            let edge = |axis: usize| {
                points
                    .iter()
                    .filter_map(|p| {
                        let q = [p[0] - center[0], p[2] - center[1]];
                        (q[axis].abs() < 1e-5).then_some((
                            (q[1 - axis] * 10_000.).round() as i32,
                            (p[1] * 10_000.).round() as i32,
                        ))
                    })
                    .collect::<BTreeSet<_>>()
            };
            seams.push((edge(0), edge(1)));
        }
        assert_eq!(seams[0].0, seams[1].0);
        assert_eq!(seams[2].0, seams[3].0);
        assert_eq!(seams[0].1, seams[2].1);
        assert_eq!(seams[1].1, seams[3].1);
        for ctx in [base(0, 0), base(22, -16), base(6, 11)] {
            let p = quarter_piece(0, 0);
            assert!(!isolated_skerry(&ctx, &p, corner_style(&ctx, &p)));
        }
    }

    #[test]
    fn lintel_beam_and_pier_do_not_overlap_on_the_facade() {
        let probe = [DOOR_HALF + 0.21, 4.05];
        for angle in [0., FRAC_PI_2] {
            let mut mesh = Architecture::default();
            lintel(&mut mesh, [0.; 3], angle, 2);
            let positions = mesh.positions.as_chunks::<3>().0;
            let coverage = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| tri.map(|i| positions[i as usize]))
                .map(|tri| tri.map(|[x, y, z]| if angle == 0. { [x, y, z] } else { [z, y, x] }))
                .filter(|tri| {
                    tri.iter()
                        .all(|p| (p[2] - WALL_THICKNESS / 2.).abs() < 1e-5)
                })
                .filter(|tri| {
                    let side = |i| {
                        let [x, y, _] = tri[i];
                        let [u, v, _] = tri[(i + 1) % 3];
                        (u - x) * (probe[1] - y) - (v - y) * (probe[0] - x)
                    };
                    let sides = [side(0), side(1), side(2)];
                    sides.iter().all(|&s| s > 0.) || sides.iter().all(|&s| s < 0.)
                })
                .count();
            assert_eq!(coverage, 1);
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
