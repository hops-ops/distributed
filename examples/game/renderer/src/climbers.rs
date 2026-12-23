//! Wall-rooted creepers grow from the surveyed bank up the actual masonry.
//! Short, separated guides leave the gateways and the rest of the frieze open.
use crate::{
    habitat::{Cover, CoverScars},
    hydrology::water_depth,
    wall_layout::{wall_pieces, WallPiece},
};
use distributed_game_world::botany::{
    pigment, train_climber, trained_climber_mesh, Colony as SurfaceColony, ColonyEdit, Detail,
    Organ, Season, Species, SupportPath, SurfacePoint,
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{PitRoomContext, PitRoomLayout, RoomTerrain, ROOM_SIZE, WALL_HEIGHT},
};

struct Wall {
    along_x: bool,
    center: f32,
    half_length: f32,
    face: f32,
}

impl Wall {
    fn from_piece(piece: &WallPiece) -> Option<Self> {
        let (width, depth) = (piece.width as f32, piece.depth as f32);
        let along_x = width > depth;
        let (center, length, transverse, thickness) = if along_x {
            (piece.x, width, piece.y, depth)
        } else {
            (piece.y, depth, piece.x, width)
        };
        if length < 6. {
            return None;
        }
        let transverse = transverse as f32;
        Some(Self {
            along_x,
            center: center as f32,
            half_length: length * 0.5,
            face: transverse - transverse.signum() * thickness * 0.5,
        })
    }

    fn point(&self, along: f32, y: f32, outward: f32) -> [f32; 3] {
        let transverse = self.face + self.face.signum() * outward;
        if self.along_x {
            [along, y, transverse]
        } else {
            [transverse, y, along]
        }
    }

    // Positive z is the solar-facing direction at the room's latitude.
    fn shade(&self) -> f32 {
        if self.along_x {
            if self.face > 0. {
                1.
            } else {
                0.
            }
        } else {
            0.5
        }
    }
}

struct Colony {
    wall: Wall,
    along: f32,
    ground: f32,
    species: Species,
    seed: u32,
    rank: f32,
}

fn chance(seed: u32, salt: u32) -> f32 {
    grid::unit(grid::hash32(seed ^ salt))
}

fn clear(layout: &PitRoomLayout, x: f32, z: f32) -> bool {
    let inside = |x0: f32, z0: f32, x1: f32, z1: f32| {
        x >= x0 - 0.5 && x <= x1 + 0.5 && z >= z0 - 0.5 && z <= z1 + 0.5
    };
    !layout.holes.iter().any(|h| inside(h.x0, h.y0, h.x1, h.y1))
        && !layout.ramps.iter().any(|r| inside(r.x0, r.y0, r.x1, r.y1))
        && !layout
            .platforms
            .iter()
            .any(|p| inside(p.x0, p.y0, p.x1, p.y1))
        && !layout
            .obstacles
            .iter()
            .any(|o| (x - o.x).powi(2) + (z - o.y).powi(2) < (o.r + 0.5).powi(2))
}

fn colonies(ctx: &PitRoomContext, layout: &PitRoomLayout, terrain: &RoomTerrain) -> Vec<Colony> {
    let mut out = Vec::with_capacity(8);
    if !matches!(layout.biome, 2 | 3) {
        return out;
    }
    let seed = grid::mix(ctx.seed, 0x29d4, ctx.x, ctx.y);
    for piece in wall_pieces(layout.open) {
        if crate::architecture::coastal_wall(ctx, &piece) {
            continue;
        }
        let Some(wall) = Wall::from_piece(&piece) else {
            continue;
        };
        // The wall's signed centre identifies it independently of which
        // other sides are open. Keep a generous buffer at doors and posts.
        let key = grid::mix(seed, 0x865, piece.x.round() as i32, piece.y.round() as i32);
        let along = wall.center + (chance(key, 1) * 2. - 1.) * (wall.half_length - 2.2);
        let [x, _, z] = wall.point(along, 0., -0.16);
        let Some((ground, _)) = terrain.surface(x, z) else {
            continue;
        };
        if water_depth(ground) > 0. || ground > WALL_HEIGHT - 0.5 || !clear(layout, x, z) {
            continue;
        }
        let axis = |p: f32| (p + HALF) * grid::CELL / ROOM_SIZE;
        let moisture = grid::moisture(ctx.seed, (ctx.x, ctx.y), (axis(x), axis(z)));
        if layout.biome == 3 && moisture < 0.52 {
            continue;
        }
        // Ivy attaches in shade, while the autumn-red creepers tolerate
        // brighter stone. Even a wet forest retains exposed masonry.
        let shade = wall.shade();
        let roll = chance(key, 2);
        let species = if roll < 0.32 + shade * 0.42 {
            Species::Ivy
        } else if roll < 0.82 {
            Species::VirginiaCreeper
        } else {
            Species::BostonIvy
        };
        let rank = chance(key, 3) + 0.40 * moisture + 0.14 * shade;
        if rank < if layout.biome == 2 { 0.60 } else { 0.90 } {
            continue;
        }
        out.push(Colony {
            wall,
            along,
            ground,
            species,
            seed: key,
            rank,
        });
    }
    out.sort_unstable_by(|a, b| b.rank.total_cmp(&a.rank).then(a.seed.cmp(&b.seed)));
    out
}

impl Colony {
    fn guide(&self) -> SupportPath {
        let w = &self.wall;
        let x = self.along;
        let y = self.ground;
        let drift = (chance(self.seed, 4) * 2. - 1.) * 0.64;
        let crest = chance(self.seed, 5) > 0.18;
        let rise = WALL_HEIGHT - y;
        let mut points = Vec::with_capacity(7);
        points.extend([
            w.point(x, y, -0.16),
            w.point(x + drift * 0.30, y + rise * 0.25, -0.065),
            w.point(x - drift * 0.28, y + rise * 0.55, -0.054),
            w.point(x + drift * 0.88, y + rise * 0.82, -0.071),
        ]);
        if crest {
            points.extend([
                w.point(x + drift, WALL_HEIGHT + 0.026, -0.046),
                w.point(x + drift * 1.2, WALL_HEIGHT + 0.016, 0.12),
                w.point(x + drift * 1.6, WALL_HEIGHT + 0.014, 0.25),
            ]);
        }
        SupportPath { points }
    }
}

fn seasonal_color(mesh: &mut Cover, species: Species, season: Season) {
    let amount = match (species, season) {
        (Species::Ivy, Season::Autumn) => 0.12,
        (Species::Ivy, Season::Winter) => 0.24,
        (_, Season::Autumn) => 0.84,
        _ => return,
    };
    let lift = |hex| pigment(hex).map(|v| v * 0.26 + v.sqrt() * 0.74);
    let info = species.info();
    let green = lift(info.green);
    let gold = lift(info.gold);
    let tint: [f32; 3] = std::array::from_fn(|i| 1. + amount * (gold[i] / green[i].max(0.01) - 1.));
    for (color, organ) in mesh
        .colors
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(&mesh.organs)
    {
        if matches!(organ, Organ::Leaf | Organ::UpperLeaf) {
            for i in 0..3 {
                color[i] *= tint[i];
            }
        }
    }
}

pub(crate) fn append(
    mesh: &mut Cover,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    detail: Detail,
    season: Season,
    scars: &CoverScars,
) {
    let (level, budget) = match detail {
        Detail::Near => (Detail::Far, 5000),
        Detail::Mid => (Detail::Stand, 1800),
        _ => return,
    };
    let max_colonies = if layout.biome == 2 { 3 } else { 2 };
    let mut added = 0;
    let mut count = 0;
    for colony in colonies(ctx, layout, terrain) {
        if count == max_colonies {
            break;
        }
        if season == Season::Winter && colony.species != Species::Ivy {
            continue;
        }
        let path = colony.guide();
        if path.points.iter().any(|&[x, _, z]| !clear(layout, x, z))
            || path.points.windows(2).any(|pair| {
                let [a, b] = [pair[0], pair[1]];
                !clear(layout, (a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5)
            })
        {
            continue;
        }
        // The botanical climber builder trains the nodes at species-specific
        // spacing and connects them by a continuous woody cordon.
        // Keep the same ranked sites on approach. A dense first plant
        // should not evict a different one when the near tier loads.
        let share = (budget - added) / (max_colonies - count);
        let mut roots = train_climber(colony.species, &path, colony.seed, 1., |_| false);
        if let Some(root) = roots.first() {
            let scar = scars.at([root.position[0], root.position[2]]);
            let recovery = (1. - scar.char * 1.35).max(0.);
            for root in &mut roots {
                root.state.recover(recovery, scar.char);
            }
        }
        let mut patch = trained_climber_mesh(&roots, level, share);
        seasonal_color(&mut patch, colony.species, season);
        added += patch.triangle_count();
        mesh.append(patch);
        count += 1;
    }
}

/// Seed small colonies on the physical block faces and upper cap. The
/// connected graph stays on a single stone surface and can spread through
/// its triangle seams; open gateways have no corresponding surface cells.
#[expect(
    clippy::too_many_arguments,
    reason = "a room sample, season and normalized growth climate"
)]
pub(crate) fn append_surface_colonies(
    mesh: &mut Cover,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    detail: Detail,
    season: Season,
    humidity: f32,
    age: f32,
    scars: &CoverScars,
) {
    let (level, budget, limit) = match detail {
        Detail::Macro | Detail::Near => (Detail::Mid, 2500, 3),
        Detail::Mid => (Detail::Far, 900, 3),
        _ => return,
    };
    let seed = grid::mix(ctx.seed, 0x2420, ctx.x, ctx.y);
    let mut candidates = Vec::new();
    for piece in wall_pieces(layout.open) {
        if crate::architecture::coastal_wall(ctx, &piece) {
            continue;
        }
        let Some(wall) = Wall::from_piece(&piece) else {
            continue;
        };
        let key = grid::mix(seed, 0x7c, piece.x.round() as i32, piece.y.round() as i32);
        let along = wall.center + (chance(key, 24) * 2. - 1.) * (wall.half_length - 2.1);
        let [x, _, z] = wall.point(along, 0., -0.16);
        if !clear(layout, x, z) {
            continue;
        }
        let Some((ground, _)) = terrain.surface(x, z) else {
            continue;
        };
        let axis = |p: f32| (p + HALF) * grid::CELL / ROOM_SIZE;
        let moisture = grid::moisture(ctx.seed, (ctx.x, ctx.y), (axis(x), axis(z)));
        let shade = wall.shade();
        let rank = chance(key, 19) + 0.36 * moisture + 0.16 * shade;
        if rank > 0.46 {
            candidates.push((rank, wall, key, along, ground, moisture));
        }
    }
    candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
    let mut remaining = budget;
    for (_, wall, key, along, ground, moisture) in candidates.into_iter().take(limit) {
        let [x, _, z] = wall.point(along, 0., -0.16);
        let scar = scars.at([x, z]);
        let recovery = (1. - scar.char * 1.2).max(0.);
        if recovery <= 0.01 {
            continue;
        }
        let wetness = (0.52 * moisture + 0.48 * humidity + 0.12 * wall.shade()).clamp(0., 1.);
        let profile = if wetness > 0.54 {
            (key % 3) as u8
        } else {
            (3 + key % 3) as u8
        };
        let cap = ground > 0.76 || chance(key, 77) < 0.38;
        let cols = 7;
        let rows = if cap { 3 } else { 4 };
        let mut points = Vec::with_capacity(cols * rows);
        let mut indices = Vec::new();
        // Blockwork is slightly recessed inside the foundation edge. The
        // colony adheres to that face, clear of the decorative metal bands.
        let face_base = ground.clamp(0.22, 0.65);
        let inward = -wall.face.signum();
        let normal = if wall.along_x {
            [0., 0., inward]
        } else {
            [inward, 0., 0.]
        };
        for j in 0..rows {
            for i in 0..cols {
                let u = along + (i as f32 / (cols - 1) as f32 - 0.5) * 1.30;
                let t = j as f32 / (rows - 1) as f32;
                let (position, normal) = if cap {
                    (
                        wall.point(u, WALL_HEIGHT + 0.002, 0.06 + t * 0.20),
                        [0., 1., 0.],
                    )
                } else {
                    (
                        wall.point(u, face_base + (1.06 - face_base) * t, 0.007),
                        normal,
                    )
                };
                points.push(SurfacePoint { position, normal });
                if i + 1 < cols && j + 1 < rows {
                    let q = (j * cols + i) as u32;
                    let n = cols as u32;
                    indices.extend([q, q + 1, q + n, q + 1, q + n + 1, q + n]);
                }
            }
        }
        let mut colony = SurfaceColony::from_mesh(&points, &indices);
        // Begin on a few joint pockets, then propagate into the attached
        // neighbors. Reconstructing this age is independent of camera LOD.
        for idx in [cols + 1, (rows - 1) * cols + 3, cols + 5] {
            colony.edit(
                points[idx].position,
                0.14 + age.clamp(0., 1.) * 0.05,
                ColonyEdit::Paint {
                    species: profile,
                    amount: (0.48 + age.clamp(0., 1.) * 0.30) * recovery,
                },
            );
        }
        let humidity = if season == Season::Winter {
            wetness * 0.83
        } else {
            wetness
        };
        let iterations = ((5. + 28. * age.clamp(0., 1.)) * recovery).round() as usize;
        for _ in 0..iterations {
            colony.advance(0.65, humidity);
        }
        let share = remaining.min(budget / limit + budget / 6);
        let mut patch = colony.mesh(level, key);
        if patch.triangle_count() > share {
            patch = colony.mesh(Detail::Stand, key);
        }
        let cost = patch.triangle_count();
        if cost <= remaining {
            remaining -= cost;
            mesh.append(patch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::botany::PlantTexture;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED, DOOR_HALF, TERRAIN_HOLE};

    fn mesh(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        ground: &RoomTerrain,
        detail: Detail,
        season: Season,
    ) -> Cover {
        let mut cover = Cover::default();
        append(
            &mut cover,
            ctx,
            layout,
            ground,
            detail,
            season,
            &CoverScars::default(),
        );
        cover
    }

    fn valid_wall_mesh(cover: &Cover, layout: &PitRoomLayout, ground: &RoomTerrain) {
        let vertices = cover.positions.as_chunks::<3>().0;
        let walls: Vec<_> = wall_pieces(layout.open)
            .iter()
            .filter_map(Wall::from_piece)
            .collect();
        assert_eq!(cover.maps.len(), vertices.len());
        assert_eq!(cover.texcoords.len(), vertices.len() * 2);
        assert_eq!(cover.wind.len(), vertices.len() * 2);
        assert_eq!(cover.colors.len(), vertices.len() * 3);
        assert!(cover.texcoords.iter().all(|v| (0. ..=1.).contains(v)));
        assert!(cover.maps.iter().all(|&m| matches!(
            m,
            PlantTexture::Stem | PlantTexture::Leaf | PlantTexture::Fruit
        )));
        for &[x, y, z] in vertices {
            assert!(y.is_finite());
            assert!(
                walls.iter().any(|w| {
                    let (along, transverse) = if w.along_x { (x, z) } else { (z, x) };
                    (transverse - w.face).abs() < 0.75
                        && (along - w.center).abs() <= w.half_length - 0.55
                        && along.abs() > DOOR_HALF + 0.55
                }),
                "climber point in a doorway, open side or corner: {x}, {y}, {z}"
            );
        }
        for &[a, b, c] in cover.indices.as_chunks::<3>().0 {
            assert_eq!(cover.maps[a as usize], cover.maps[b as usize]);
            assert_eq!(cover.maps[b as usize], cover.maps[c as usize]);
        }
        if !vertices.is_empty() {
            assert!(cover.maps.contains(&PlantTexture::Stem));
            assert!(
                vertices
                    .iter()
                    .zip(&cover.organs)
                    .any(|(&[x, y, z], organ)| {
                        *organ == Organ::Stem
                            && ground
                                .surface(x, z)
                                .is_some_and(|(h, _)| (h - y).abs() < 0.04)
                    }),
                "a populated wall must have a stem at the bank"
            );
        }
    }

    #[test]
    fn surface_colonies_follow_real_stone_and_grow_in_seed_order() {
        let mut found = false;
        for (x, y) in [(0, 0), (-1, -2), (1, 0), (3, 4), (-3, -1)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let build = |age, scars: &CoverScars| {
                let mut cover = Cover::default();
                append_surface_colonies(
                    &mut cover,
                    &ctx,
                    &layout,
                    &ground,
                    Detail::Near,
                    Season::Summer,
                    0.9,
                    age,
                    scars,
                );
                cover
            };
            let clear = CoverScars::default();
            let young = build(0., &clear);
            let mature = build(1., &clear);
            assert_eq!(mature, build(1., &clear));
            let burnt = CoverScars::from_woodland(&"_".repeat(100));
            assert_eq!(build(1., &burnt), Cover::default());
            assert!(mature.triangle_count() <= 2500);

            if young.triangle_count() == 0 {
                continue;
            }
            let area = |cover: &Cover| {
                let p = cover.positions.as_chunks::<3>().0;
                cover
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[a, b, c]| {
                        let [a, b, c] = [p[a as usize], p[b as usize], p[c as usize]];
                        let ab: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
                        let ac: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
                        let n = [
                            ab[1] * ac[2] - ab[2] * ac[1],
                            ab[2] * ac[0] - ab[0] * ac[2],
                            ab[0] * ac[1] - ab[1] * ac[0],
                        ];
                        n.iter().map(|v| v * v).sum::<f32>().sqrt() * 0.5
                    })
                    .sum::<f32>()
            };
            found |= area(&mature) > area(&young);
            assert!(mature.maps.iter().all(|&m| m == PlantTexture::Surface));
            let walls: Vec<_> = wall_pieces(layout.open)
                .iter()
                .filter(|p| !crate::architecture::coastal_wall(&ctx, p))
                .filter_map(Wall::from_piece)
                .collect();
            for &[x, y, z] in mature.positions.as_chunks::<3>().0 {
                assert!(
                    walls.iter().any(|w| {
                        let (along, transverse) = if w.along_x { (x, z) } else { (z, x) };
                        (transverse - w.face).abs() < 0.38
                            && (along - w.center).abs() <= w.half_length - 0.65
                            && (0.0..=WALL_HEIGHT + 0.15).contains(&y)
                    }),
                    "outlying colony position {x}, {y}, {z}"
                );
            }
        }
        assert!(found);
    }

    #[test]
    fn exposed_rock_spans_have_no_floating_masonry_colonies() {
        let mut seen = 0;
        for (x, y) in [(-22, -7), (10, -7), (-6, -6), (-14, -4), (9, -6)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let mut layout = pit_room(&ctx);
            layout.open = 0;
            layout.biome = 2;
            let ground = terrain(&ctx);
            let pieces = wall_pieces(layout.open);
            let rock: Vec<_> = pieces
                .iter()
                .filter(|p| crate::architecture::coastal_wall(&ctx, p))
                .filter_map(Wall::from_piece)
                .collect();
            seen += rock.len();
            let on_rock = |[x, _, z]: [f32; 3]| {
                rock.iter().any(|w| {
                    let (along, across) = if w.along_x { (x, z) } else { (z, x) };
                    (across - w.face).abs() < 0.5 && (along - w.center).abs() < w.half_length - 0.65
                })
            };
            for c in colonies(&ctx, &layout, &ground) {
                assert!(c.guide().points.iter().all(|p| !on_rock(*p)));
            }
            let mut cover = Cover::default();
            append_surface_colonies(
                &mut cover,
                &ctx,
                &layout,
                &ground,
                Detail::Near,
                Season::Summer,
                0.9,
                1.0,
                &CoverScars::default(),
            );
            assert!(cover
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| !on_rock(*p)));
        }
        assert!(seen >= 3);
    }

    #[test]
    fn room_climbers_follow_biomes_walls_and_tier_budgets() {
        let mut total = [0; 4];
        let mut climbed = false;
        for (x, y) in [
            (0, 0),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, 2),
            (-2, 2),
            (0, -2),
            (-2, 0),
            (-2, 1),
            (2, 0),
            (3, 0),
            (0, -3),
            (-3, 0),
            (0, -5),
            (2, 3),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let near = mesh(&ctx, &layout, &ground, Detail::Near, Season::Summer);
            let mid = mesh(&ctx, &layout, &ground, Detail::Mid, Season::Summer);
            valid_wall_mesh(&near, &layout, &ground);
            valid_wall_mesh(&mid, &layout, &ground);
            assert!(near.triangle_count() <= 5000);
            assert!(mid.triangle_count() <= 1800);
            // Stems at the bank mark the same rooted colony at either tier.
            // A different density must not displace a whole site.
            let roots = |mesh: &Cover| {
                mesh.positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(&mesh.organs)
                    .filter_map(|(&[x, y, z], organ)| {
                        (*organ == Organ::Stem
                            && ground
                                .surface(x, z)
                                .is_some_and(|(h, _)| (h - y).abs() < 0.03))
                        .then_some([x, z])
                    })
                    .collect::<Vec<_>>()
            };
            let near_roots = roots(&near);
            let mid_roots = roots(&mid);
            for (from, to) in [(&near_roots, &mid_roots), (&mid_roots, &near_roots)] {
                for &[a, b] in from {
                    assert!(
                        to.iter().any(|&[x, z]| (a - x).hypot(b - z) < 0.50),
                        "missing root at {a}, {b} in {ctx:?}"
                    );
                }
            }
            assert_eq!(
                mesh(&ctx, &layout, &ground, Detail::Far, Season::Summer),
                Cover::default()
            );
            total[layout.biome as usize] += near.triangle_count();
            climbed |= near
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .any(|&[_, y, _]| y > WALL_HEIGHT + 0.1);
        }
        assert_eq!(total[0], 0);
        assert_eq!(total[1], 0);
        assert!(total[2] > 0 && total[3] > 0 && total[2] > total[3]);
        assert!(climbed, "some vines must reach over their parapet");
    }

    #[test]
    fn trained_guides_start_at_the_surveyed_bank_and_omit_openings() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut layout = pit_room(&ctx);
        let mut ground = terrain(&ctx);
        let candidates = colonies(&ctx, &layout, &ground);
        assert!(!candidates.is_empty());
        for colony in candidates {
            let path = colony.guide();
            let roots = train_climber(colony.species, &path, colony.seed, 1., |_| false);
            let [x, h, z] = roots[0].position;
            assert_eq!(h, ground.surface(x, z).unwrap().0);
            assert!(roots.iter().all(|r| {
                let p = r.position;
                p[1] >= h && (p[0].abs().max(p[2].abs()) - HALF).abs() < 0.3
            }));
        }
        let summer = mesh(&ctx, &layout, &ground, Detail::Near, Season::Summer);
        assert!(!summer.indices.is_empty());
        assert_eq!(
            summer,
            mesh(&ctx, &layout, &ground, Detail::Near, Season::Summer)
        );
        let autumn = mesh(&ctx, &layout, &ground, Detail::Near, Season::Autumn);
        assert_eq!(summer.positions, autumn.positions);
        assert_ne!(summer.colors, autumn.colors);
        ground.heights.fill(TERRAIN_HOLE);
        assert_eq!(
            mesh(&ctx, &layout, &ground, Detail::Near, Season::Summer),
            Cover::default()
        );
        layout.open = 15;
        assert_eq!(
            mesh(&ctx, &layout, &terrain(&ctx), Detail::Near, Season::Summer),
            Cover::default()
        );
    }
}
