//! Seeded, room-local sun temple remains. The stonework stays inside the
//! collision footprints and trees spread their branches above head height.
use crate::wall_layout::{wall_pieces, WallPiece};
use distributed_game_world::architecture::{
    add, blend, gateway, plan, rock_cut, tint, Color, FireBowl, Mesh as Architecture, ObjectKind,
    ObjectSite, Palette, PavedDeck, Point, Random, Region, Surface, BRONZE, DEEP_TEAL, GOLD, TEAL,
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{
        drainage::BASIN, PitRoomContext, PitRoomLayout, Platform, Ramp, RoomTerrain, DOOR_HALF,
        WALL_HEIGHT, WALL_THICKNESS,
    },
};
use std::f32::consts::FRAC_PI_2;

fn region(biome: u8) -> Region {
    match biome {
        0 => Region::Highlands,
        1 => Region::Steppe,
        2 => Region::Forest,
        _ => Region::Meadow,
    }
}

/// Map a wall-local (length, height, depth) frame to room coordinates.
/// Both orientations are rotations, so triangle winding is preserved.
struct WallFrame {
    origin: Point,
    along_x: bool,
    length: f32,
    depth: f32,
}

impl WallFrame {
    fn new(piece: &WallPiece) -> Self {
        let along_x = piece.width >= piece.depth;
        Self {
            origin: [piece.x as f32, 0., piece.y as f32],
            along_x,
            length: piece.width.max(piece.depth) as f32,
            depth: piece.width.min(piece.depth) as f32,
        }
    }

    fn point(&self, p: Point) -> Point {
        add(
            self.origin,
            if self.along_x { p } else { [-p[2], p[1], p[0]] },
        )
    }

    // A long stone block with clipped corners and bevels on its upper edges.
    // The bottom is embedded in the bed joint, so its underside is omitted.
    fn block(&self, mesh: &mut Architecture, center: Point, size: Point, color: Color, bevel: f32) {
        let ring = |inset: f32, y: f32| {
            let x = size[0] * 0.5 - inset;
            let z = size[2] * 0.5 - inset;
            let k = bevel.min(x * 0.45).min(z * 0.45);
            [
                [x, y, z - k],
                [x - k, y, z],
                [-x + k, y, z],
                [-x, y, z - k],
                [-x, y, -z + k],
                [-x + k, y, -z],
                [x - k, y, -z],
                [x, y, -z + k],
            ]
            .map(|p| self.point(add(p, center)))
        };
        let base = ring(0., 0.);
        let shoulder = ring(0., size[1] - bevel);
        let upper = ring(bevel, size[1]);
        mesh.join(&base, &shoulder, color);
        mesh.join(&shoulder, &upper, tint(color, 1.15));
        mesh.top(&upper, tint(color, 1.08));
    }

    fn wall(&self, mesh: &mut Architecture, palette: &Palette, rng: &mut Random) {
        let d = self.depth;
        let len = self.length;
        let stone = palette.stone;
        // The surveyed ground can taper under the outside edge of a wall.
        // Sink the footing to the water table, preserving the top course.
        self.block(
            mesh,
            [0., BASIN.level(), 0.],
            [len, 0.18 - BASIN.level(), d],
            tint(stone, 0.75),
            0.012,
        );
        self.block(
            mesh,
            [0., 0.17, 0.],
            [len - 0.01, 1.24, d - 0.065],
            tint(stone, 0.42),
            0.01,
        );
        for row in 0..3 {
            let count = (len / 1.95).ceil() as usize + row % 2;
            let mut left = -len * 0.5;
            for i in 0..count {
                let right = if i + 1 == count {
                    len * 0.5
                } else {
                    -len * 0.5 + len * (i + 1) as f32 / count as f32 + rng.range(-0.16, 0.16)
                };
                let color = tint(stone, rng.range(0.73, 1.12));
                self.block(
                    mesh,
                    [(left + right) / 2., 0.20 + row as f32 * 0.315, 0.],
                    [right - left - 0.025, 0.293, d - 0.025],
                    color,
                    0.018,
                );
                left = right;
            }
        }
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.145, 0.], [len, 0.041, d - 0.02], BRONZE, 0.006);
        });
        mesh.with_surface(Surface::Roof, |mesh| {
            self.block(
                mesh,
                [0., 1.186, 0.],
                [len - 0.008, 0.15, d - 0.031],
                DEEP_TEAL,
                0.008,
            )
        });
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.336, 0.], [len, 0.042, d - 0.015], GOLD, 0.005);
        });
        self.block(
            mesh,
            [0., 1.378, 0.],
            [len, WALL_HEIGHT - 1.378, d],
            stone,
            0.025,
        );

        // Inlaid diamond-and-chevron frieze on both faces. It lies outside
        // the recessed turquoise course but within the cornice's footprint.
        let n = (len / 0.69).floor() as usize;
        for i in 0..n {
            let x = len * ((i as f32 + 0.5) / n as f32 - 0.5);
            for side in [-1., 1.] {
                let z = side * (d * 0.5 - 0.006);
                let face = if i % 3 == 0 { GOLD } else { TEAL };
                let diamond = [
                    [x - 0.11, 1.261, z],
                    [x, 1.207, z],
                    [x + 0.11, 1.261, z],
                    [x, 1.315, z],
                ];
                mesh.face_as(
                    &diamond.map(|p| self.point(p)),
                    face,
                    if i % 3 == 0 {
                        Surface::Metal
                    } else {
                        Surface::Roof
                    },
                );
                let chevron = [
                    [x + 0.19, 1.216, z],
                    [x + 0.27, 1.261, z],
                    [x + 0.19, 1.305, z],
                    [x + 0.23, 1.261, z],
                ];
                mesh.face_as(
                    &chevron.map(|p| self.point(p)),
                    tint(GOLD, 0.76),
                    Surface::Metal,
                );
            }
        }
        for _ in 0..(len / 3.5).ceil() as usize {
            let x = rng.range(-len * 0.45, len * 0.45);
            // A spread of moss on the cap, trailing small leaves over the edge.
            let span = rng.range(0.27, 0.68).min(len * 0.25);
            for _ in 0..5 {
                let a = (x + rng.range(-span, span)).clamp(-len * 0.5 + 0.04, len * 0.5 - 0.26);
                let b = a + rng.range(0.09, 0.18);
                mesh.face_as(
                    &[
                        [a, WALL_HEIGHT + 0.002, -d * 0.22],
                        [a + 0.07, WALL_HEIGHT + 0.003, d * 0.15],
                        [b, WALL_HEIGHT + 0.002, d * 0.24],
                        [b + 0.04, WALL_HEIGHT + 0.002, -d * 0.12],
                    ]
                    .map(|p| self.point(p)),
                    tint(palette.moss, rng.range(0.72, 1.12)),
                    Surface::Foliage,
                );
            }
            for side in [-1., 1.] {
                let z = side * (d * 0.5 - 0.002);
                let steps = 3 + (rng.sample() * 5.) as usize;
                for j in 0..steps {
                    let y = 1.48 - j as f32 * 0.14;
                    let x = x + (j as f32 * 1.6).sin() * 0.10;
                    let color = tint(palette.moss, rng.range(0.72, 1.18));
                    for sign in [-1., 1.] {
                        mesh.face_as(
                            &[
                                [x, y + 0.05, z],
                                [x + sign * 0.14, y + 0.015, z],
                                [x + sign * 0.15, y - 0.12, z],
                                [x + sign * 0.045, y - 0.07, z],
                            ]
                            .map(|p| self.point(p)),
                            color,
                            Surface::Foliage,
                        );
                    }
                }
            }
        }
    }

    fn post(&self, mesh: &mut Architecture, palette: &Palette) {
        let d = self.depth;
        let stone = palette.stone;
        self.block(
            mesh,
            [0., BASIN.level(), 0.],
            [d, 0.26 - BASIN.level(), d],
            tint(stone, 0.72),
            0.016,
        );
        self.block(
            mesh,
            [0., 0.26, 0.],
            [d - 0.03, 1.02, d - 0.03],
            stone,
            0.02,
        );
        mesh.with_surface(Surface::Metal, |mesh| {
            self.block(mesh, [0., 1.28, 0.], [d, 0.07, d], GOLD, 0.01);
        });
        mesh.with_surface(Surface::Roof, |mesh| {
            self.block(mesh, [0., 1.35, 0.], [d - 0.01, 0.13, d - 0.01], TEAL, 0.01);
        });
        self.block(mesh, [0., 1.48, 0.], [d, 0.12, d], stone, 0.02);
    }
}

fn height(terrain: &RoomTerrain, x: f32, z: f32) -> f32 {
    terrain.surface(x, z).map_or(0., |(h, _)| h)
}

/// Every trench is snapped to the same lattice as the terrain triangles.
/// Read the lattice itself because a cell on the missing side has no surface.
pub(crate) fn line_trenches(
    mesh: &mut Architecture,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<std::ops::Range<usize>> {
    let palette = Palette::for_region(region(layout.biome));
    let mut volcanic = Vec::new();
    for (i, h) in layout.holes.iter().enumerate() {
        let mut rim = Vec::new();
        let corners = [(h.x0, h.y0), (h.x1, h.y0), (h.x1, h.y1), (h.x0, h.y1)];
        for (side, &(x, z)) in corners.iter().enumerate() {
            let (end_x, end_z) = corners[(side + 1) % 4];
            let dx = end_x - x;
            let dz = end_z - z;
            let steps = (dx.abs().max(dz.abs()) / terrain.cell).round() as usize;
            let (step_x, step_z) = (dx / steps as f32, dz / steps as f32);
            for k in 0..steps {
                let x = x + k as f32 * step_x;
                let z = z + k as f32 * step_z;
                let col = ((x - terrain.min_x) / terrain.cell).round() as usize;
                let row = ((z - terrain.min_y) / terrain.cell).round() as usize;
                let height = terrain.heights[row * usize::from(terrain.nx) + col];
                rim.push([x, height, z]);
            }
        }
        let seed = grid::mix(ctx.seed, 7230 + i as u32, ctx.x, ctx.y);
        let first = mesh.materials.len();
        rock_cut(mesh, &rim, -4., &palette, seed);
        if crate::fissure::active(ctx, layout, i) {
            volcanic.push(first..mesh.materials.len());
        }
    }
    volcanic
}

fn ramp_deck(ramp: &Ramp) -> PavedDeck {
    let (dx, dz) = (ramp.x1 - ramp.x0, ramp.y1 - ramp.y0);
    let (origin, length, width) = match ramp.uphill {
        0 => ([ramp.x0, ramp.y0], dx, dz),
        1 => ([ramp.x1, ramp.y1], dx, dz),
        2 => ([ramp.x1, ramp.y0], dz, dx),
        _ => ([ramp.x0, ramp.y1], dz, dx),
    };
    PavedDeck {
        origin,
        length,
        width,
        direction: ramp.uphill,
        bottom: 0.,
        low: 0.,
        high: ramp.height,
    }
}

fn platform_deck(platform: &Platform) -> PavedDeck {
    PavedDeck {
        origin: [platform.x0, platform.y0],
        length: platform.x1 - platform.x0,
        width: platform.y1 - platform.y0,
        direction: 0,
        bottom: if platform.height > 0. { 0. } else { -4. },
        low: platform.height,
        high: platform.height,
    }
}

/// The same edge is keyed by the lower coordinate from both room owners.
/// Each owner's arch occupies only its half of the existing wall thickness.
fn gateway_site(ctx: &PitRoomContext, edge: u8) -> Option<(Point, f32, u8)> {
    let out = HALF + WALL_THICKNESS * 0.5;
    let (cell, center, angle, salt) = match edge {
        1 => ((ctx.x, ctx.y), [out, 0., 0.], FRAC_PI_2, 7220),
        2 => (
            (ctx.x.wrapping_sub(1), ctx.y),
            [-out, 0., 0.],
            FRAC_PI_2,
            7220,
        ),
        4 => ((ctx.x, ctx.y), [0., 0., out], 0., 7221),
        8 => ((ctx.x, ctx.y.wrapping_sub(1)), [0., 0., -out], 0., 7221),
        _ => return None,
    };
    let key = grid::mix(ctx.seed, salt, cell.0, cell.1);
    let biome = grid::biome(ctx.seed, cell, (grid::CELL * 0.5, grid::CELL * 0.5));
    (!key.is_multiple_of(3)).then_some((center, angle, biome))
}

pub(crate) fn build(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Architecture {
    assemble(ctx, layout, terrain, |_, _| {})
}

/// Keep both halves of an arch in the lower owner's stone, even when the
/// wall behind each jamb belongs to a different region.
pub(crate) fn build_finished(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> (Architecture, Vec<u8>) {
    let mut overrides = Vec::new();
    let mesh = assemble(ctx, layout, terrain, |range, stone| {
        if stone != layout.biome {
            overrides.push((range, stone));
        }
    });
    let mut tags = finish_codes(&mesh, layout.biome, &[]);
    for (range, stone) in overrides {
        for code in &mut tags[range] {
            if *code < 4 {
                *code = stone.min(3);
            }
        }
    }
    (mesh, tags)
}

fn assemble(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    mut record_gate: impl FnMut(std::ops::Range<usize>, u8),
) -> Architecture {
    let mut mesh = Architecture::default();
    let mut rng = Random::new(grid::mix(ctx.seed, 7219, ctx.x, ctx.y));
    let palette = Palette::for_region(region(layout.biome));
    let pieces = wall_pieces(layout.open);
    for piece in &pieces {
        let frame = WallFrame::new(piece);
        if frame.length > 1. {
            frame.wall(&mut mesh, &palette, &mut rng);
        } else {
            frame.post(&mut mesh, &palette);
        }
    }
    let visual_region = region(layout.biome);
    let sites: Vec<_> = layout
        .obstacles
        .iter()
        .map(|o| ObjectSite {
            center: [o.x, o.y],
            radius: o.r,
            kind: match o.look {
                1 => ObjectKind::Boulder,
                2 => ObjectKind::Tree,
                3 => ObjectKind::Crystal,
                _ => ObjectKind::Column,
            },
        })
        .collect();
    let seed = grid::mix(ctx.seed, 7219, ctx.x, ctx.y);
    let recipes = plan(seed, visual_region, &sites);
    for (i, (o, recipe)) in layout.obstacles.iter().zip(recipes).enumerate() {
        let origin = [o.x, height(terrain, o.x, o.y), o.y];
        let key = grid::hash32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
        recipe.emit(&mut mesh, origin, o.r, visual_region, key);
    }
    for edge in [1, 2, 4, 8] {
        if layout.open & edge != 0 {
            continue;
        }
        if let Some((center, angle, biome)) = gateway_site(ctx, edge) {
            let first = mesh.materials.len();
            gateway(
                &mut mesh,
                center,
                angle,
                DOOR_HALF,
                WALL_THICKNESS,
                region(biome),
            );
            record_gate(first..mesh.materials.len(), biome);
        }
    }
    for platform in &layout.platforms {
        platform_deck(platform).pave(&mut mesh, palette.stone, &mut rng);
    }
    for ramp in &layout.ramps {
        let stone = if ramp.walkable() {
            palette.stone
        } else {
            blend(palette.stone, [0.83, 0.40, 0.20], 0.50)
        };
        ramp_deck(ramp).pave(&mut mesh, stone, &mut rng);
    }
    // The rare layout with fewer than two obstacles still has corner posts.
    // These small wall-top dishes are outside the traversal area.
    for p in pieces.iter().filter(|p| p.width.max(p.depth) < 1.) {
        if mesh.hearths.len() >= 2 {
            break;
        }
        let origin = [p.x as f32, WALL_HEIGHT, p.y as f32];
        mesh.with_surface(Surface::Metal, |mesh| {
            mesh.lathe(
                origin,
                &[
                    (0., 0.10, BRONZE),
                    (0.05, 0.17, GOLD),
                    (0.10, 0.18, GOLD),
                    (0.10, 0.14, BRONZE),
                    (0.035, 0.07, [0.17, 0.075, 0.03]),
                ],
                8,
                0.,
                0.,
            )
        });
        mesh.hearths.push(FireBowl {
            origin: add(origin, [0., 0.064, 0.]),
            radius: 0.14,
        });
    }
    mesh
}

/// Layer codes used by masonry.wgsl. The four regional stones lead the
/// array, then a separate material for each craft. Both cuts use basalt.
/// The extra two codes identify which walls should pick up heat from below.
pub(crate) fn finish_codes(
    mesh: &Architecture,
    biome: u8,
    hot_faces: &[std::ops::Range<usize>],
) -> Vec<u8> {
    let mut codes: Vec<u8> = mesh
        .materials
        .iter()
        .map(|surface| match surface {
            Surface::Masonry => biome.min(3),
            Surface::Rock => 4,
            Surface::Timber => 5,
            Surface::Roof => 6,
            Surface::Metal => 7,
            Surface::Foliage => 8,
            Surface::Fabric => 9,
            Surface::Crystal => 10,
            Surface::Cut => 11,
        })
        .collect();
    for vertices in hot_faces {
        codes[vertices.clone()].fill(12);
    }
    codes
}

/// Use metres for the facade projection, with one projection for every
/// vertex on a face. Faces have independent vertices, including on bevels.
pub(crate) fn facade_uv(mesh: &Architecture) -> Vec<f32> {
    let mut uv = vec![0.; mesh.positions.len() / 3 * 2];
    let point = |i: u32| {
        let j = i as usize * 3;
        [
            mesh.positions[j],
            mesh.positions[j + 1],
            mesh.positions[j + 2],
        ]
    };
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        let o = point(a);
        let delta = |i| add(point(i), o.map(|v| -v));
        let [x, y, z] = delta(b);
        let [u, v, w] = delta(c);
        let [nx, ny, nz] = [y * w - z * v, z * u - x * w, x * v - y * u].map(f32::abs);
        for i in [a, b, c] {
            let [x, y, z] = point(i);
            let [u, v] = if ny >= nx.max(nz) {
                [x, -z]
            } else if nx > nz {
                [-z, y]
            } else {
                [x, y]
            };
            let index = i as usize * 2;
            uv[index] = u / 1.5;
            uv[index + 1] = v / 1.5;
        }
    }
    uv
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn hot_rock_and_regional_finishes_keep_their_own_faces() {
        let mut seen = [false; 13];
        for (x, y) in [
            (22, -16),
            (0, -6),
            (1, 4),
            (6, -3),
            (-4, 1),
            (3, -4),
            (-8, -2),
            (-6, 0),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mut mesh = build(&ctx, &layout, &ground);
            let start = mesh.materials.len();
            let hot = line_trenches(&mut mesh, &ctx, &layout, &ground);
            assert_eq!(
                hot.len(),
                (0..layout.holes.len())
                    .filter(|&i| crate::fissure::active(&ctx, &layout, i))
                    .count()
            );
            let tags = finish_codes(&mesh, layout.biome, &hot);
            assert_eq!(tags.len() * 3, mesh.positions.len());
            for (i, (&surface, &tag)) in mesh.materials.iter().zip(&tags).enumerate() {
                seen[usize::from(tag)] = true;
                assert_eq!(tag >= 11, i >= start);
                assert_eq!(tag == 12, hot.iter().any(|v| v.contains(&i)));
                assert_eq!(tag == layout.biome, surface == Surface::Masonry);
            }
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let code = |n: u32| tags[n as usize];
                assert_eq!([code(a), code(b)], [code(c); 2]);
            }
        }
        for role in [0, 1, 2, 3, 5, 6, 7, 8, 11, 12] {
            assert!(seen[role], "Missing surface {role}");
        }
    }

    #[test]
    fn trench_lips_follow_the_actual_grid_including_on_hills() {
        let mut raised = false;
        for (x, y) in [
            (22, -16),
            (-3, -1),
            (0, 0),
            (-5, -2),
            (5, 5),
            (-4, 3),
            (7, -2),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mut cut = Architecture::default();
            line_trenches(&mut cut, &ctx, &layout, &ground);
            let points = cut.positions.as_chunks::<3>().0;
            assert_eq!(points.is_empty(), layout.holes.is_empty());
            assert!(cut.indices.len() / 3 <= 2800 * layout.holes.len());
            for hole in &layout.holes {
                let visible = crate::terrain_mesh::visible_terrain(&ground);
                for &[u, h, v] in visible.positions.as_chunks::<3>().0 {
                    if !hole.contains(u, v)
                        || (u != hole.x0 && u != hole.x1 && v != hole.y0 && v != hole.y1)
                    {
                        continue;
                    }
                    assert!(
                        points.contains(&[u, h, v]),
                        "missing rim at {x}, {y}: {u} {h} {v}"
                    );
                    raised |= h > 0.1;
                }
            }
        }
        assert!(raised, "include a trench with an elevated lip");
    }

    #[test]
    fn architecture_is_seeded_finite_and_bounded() {
        for (x, y) in [(-3, -1), (-1, -2), (0, 0), (3, 4), (1, 1), (-5, 2)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let mesh = build(&ctx, &layout, &ground);
            let repeated = build(&ctx, &layout, &ground);
            assert_eq!(mesh.positions, repeated.positions);
            assert_eq!(mesh.indices, repeated.indices);
            assert_eq!(mesh.colors, repeated.colors);
            assert_eq!(mesh.hearths, repeated.hearths);
            assert!(mesh.positions.len() <= 225_000);
            assert!(mesh.indices.len() <= 120_000);
            assert_eq!(mesh.positions.len(), mesh.colors.len());
            let uv = facade_uv(&mesh);
            assert_eq!(uv.len() * 3, mesh.positions.len() * 2);
            assert!(uv.iter().all(|p| p.is_finite()));
            assert!(uv.iter().any(|p| p.abs() > 2.));
            assert!(mesh.positions.iter().all(|p| p.is_finite()));
            assert!(mesh.colors.iter().all(|p| (0.0..=1.0).contains(p)));
            assert!(mesh
                .indices
                .iter()
                .all(|i| (*i as usize) < mesh.positions.len() / 3));
            assert!((2..=4).contains(&mesh.hearths.len()));
        }
    }

    #[test]
    fn neighbourhood_architecture_has_a_fixed_geometry_budget() {
        let mut triangles = 0;
        for y in -4..=0 {
            for x in -3..=1 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let mesh = build(&ctx, &pit_room(&ctx), &terrain(&ctx));
                assert!(mesh.positions.len() <= 225_000);
                assert!(mesh.indices.len() <= 120_000);
                triangles += mesh.indices.len() / 3;
            }
        }
        assert!(triangles <= 600_000);
    }

    #[test]
    fn adjoining_rooms_agree_on_gateway_placement_and_style() {
        for (x, y) in [(-2, -3), (0, 0), (7, 3), (i32::MAX, i32::MIN)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let east = PitRoomContext {
                x: x.wrapping_add(1),
                ..ctx
            };
            let north = PitRoomContext {
                y: y.wrapping_add(1),
                ..ctx
            };
            assert_eq!(
                gateway_site(&ctx, 1).map(|(_, angle, region)| (angle, region)),
                gateway_site(&east, 2).map(|(_, angle, region)| (angle, region))
            );
            assert_eq!(
                gateway_site(&ctx, 4).map(|(_, angle, region)| (angle, region)),
                gateway_site(&north, 8).map(|(_, angle, region)| (angle, region))
            );
        }
    }

    #[test]
    fn a_shared_gateway_uses_its_owners_stone_and_keeps_the_metal_trim() {
        let mut ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let (center, angle, owner) = (0..20)
            .find_map(|x| {
                ctx.x = x;
                gateway_site(&ctx, 2)
            })
            .expect("west gate");
        let mut layout = pit_room(&ctx);
        layout.open = 1 | 4 | 8;
        layout.biome = (owner + 1) % 4;
        let (mesh, tags) = build_finished(&ctx, &layout, &terrain(&ctx));
        let mut standalone = Architecture::default();
        gateway(
            &mut standalone,
            center,
            angle,
            DOOR_HALF,
            WALL_THICKNESS,
            region(owner),
        );
        let expected = standalone
            .materials
            .iter()
            .filter(|&&m| m == Surface::Masonry)
            .count();
        assert!(expected > 0);
        assert_eq!(tags.iter().filter(|&&v| v == owner).count(), expected);
        assert!(tags.contains(&layout.biome));
        for (&code, &surface) in tags.iter().zip(&mesh.materials) {
            assert_eq!(code == 7, surface == Surface::Metal);
        }
    }

    #[test]
    fn paved_ramps_and_platforms_preserve_the_collision_surface() {
        let check = |deck: PavedDeck, bounds: [f32; 4], plane: &dyn Fn(f32, f32) -> f32| {
            let mut mesh = Architecture::default();
            deck.pave(
                &mut mesh,
                Palette::for_region(Region::Meadow).stone,
                &mut Random::new(19),
            );
            let points = mesh.positions.as_chunks::<3>().0;
            for &[x, y, z] in points {
                assert!(x >= bounds[0] - 1e-5 && x <= bounds[1] + 1e-5);
                assert!(z >= bounds[2] - 1e-5 && z <= bounds[3] + 1e-5);
                assert!(y >= deck.bottom - 1e-5 && y <= plane(x, z) + 1e-5);
            }
            let area: f32 = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|ids| {
                    let [a, b, c] = ids.map(|i| points[i as usize]);
                    if [a, b, c]
                        .iter()
                        .all(|p| (p[1] - plane(p[0], p[2])).abs() < 1e-5)
                    {
                        ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs() * 0.5
                    } else {
                        0.
                    }
                })
                .sum();
            assert!((area - deck.length * deck.width).abs() < 1e-4);
        };
        let bounds = [-3., 2., 4., 7.];
        for uphill in 0..4 {
            let ramp = Ramp {
                x0: bounds[0],
                x1: bounds[1],
                y0: bounds[2],
                y1: bounds[3],
                height: 1.7,
                uphill,
                degrees: 30,
            };
            check(ramp_deck(&ramp), bounds, &|x, z| {
                ramp.height
                    * match uphill {
                        0 => (x + 3.) / 5.,
                        1 => (2. - x) / 5.,
                        2 => (z - 4.) / 3.,
                        _ => (7. - z) / 3.,
                    }
            });
        }
        for height in [0., 1.3] {
            let platform = Platform {
                x0: bounds[0],
                x1: bounds[1],
                y0: bounds[2],
                y1: bounds[3],
                height,
            };
            check(platform_deck(&platform), bounds, &|_, _| height);
        }
    }

    #[test]
    fn stone_wall_stays_within_the_collision_footprint() {
        let palette = Palette::for_region(Region::Meadow);
        for piece in wall_pieces(0) {
            let frame = WallFrame::new(&piece);
            let mut mesh = Architecture::default();
            if frame.length > 1. {
                frame.wall(&mut mesh, &palette, &mut Random::new(19));
            } else {
                frame.post(&mut mesh, &palette);
            }
            assert!(
                mesh.positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|p| p[1] <= BASIN.level()),
                "foot course must meet the bank under the outer face"
            );
            for p in mesh.positions.as_chunks::<3>().0 {
                assert!(
                    (p[0] - piece.x as f32).abs() <= piece.width as f32 / 2. + 0.001,
                    "{p:?}"
                );
                assert!(
                    (p[2] - piece.y as f32).abs() <= piece.depth as f32 / 2. + 0.001,
                    "{p:?}"
                );
                assert!(p[1] <= WALL_HEIGHT + 0.004);
            }
        }
    }
}
