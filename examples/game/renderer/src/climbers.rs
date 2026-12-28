//! Creepers on the walls between the rooms. They grow from the surveyed bank up the
//! actual masonry and leave the gateways open.
use crate::{
    habitat::{Cover, CoverScars},
    hydrology::water_depth,
    wall_layout::{wall_pieces, WallPiece},
};
use distributed_game_world::botany::{
    creep, creeper_mesh, pigment, Colony as SurfaceColony, ColonyEdit, Detail, Joint, Organ,
    Season, Species, SurfacePoint,
};
use distributed_game_world::masonry::{Frame, Material, Plan, Seat, Touch};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{PitRoomContext, PitRoomLayout, RoomTerrain, ROOM_SIZE, WALL_HEIGHT, WALL_THICKNESS},
};

/// How many joints one has when it is old.
const JOINTS: usize = 260;
/// How far before its wall one is rooted (m), with the wall of the next room between.
const OUT: f32 = WALL_THICKNESS + 0.2;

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

    /// What a creeper may hold on to: this wall and that of the next room before it.
    /// The ends stay free.
    fn plan(&self) -> Plan {
        const FREE: f32 = 1.25;
        /// It stands so deep in the ground.
        const DEEP: f32 = 1.;
        let half = self.half_length - FREE;
        let [a, b] =
            [-WALL_THICKNESS, WALL_THICKNESS].map(|deep| self.point(self.center - half, 0., deep));
        let mm = |v: f32| (v * 1e3).round() as i16;
        let mut size = [2. * WALL_THICKNESS, 2. * WALL_THICKNESS, DEEP + WALL_HEIGHT];
        size[usize::from(!self.along_x)] = 2. * half;
        let mut plan = Plan::new(Frame::level([0.; 3]));
        plan.seats.push(Seat::new(
            [a[0].min(b[0]), a[2].min(b[2]), -DEEP].map(mm),
            size.map(mm),
            Material::Limestone,
        ));
        plan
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
    moisture: f32,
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
        if crate::architecture::natural_wall(ctx, &piece) {
            continue;
        }
        let Some(wall) = Wall::from_piece(&piece) else {
            continue;
        };
        // The wall's signed centre identifies it independently of which
        // other sides are open. Keep a generous buffer at doors and posts.
        let key = grid::mix(seed, 0x865, piece.x.round() as i32, piece.y.round() as i32);
        let along = wall.center + (chance(key, 1) * 2. - 1.) * (wall.half_length - 2.2);
        let [x, _, z] = wall.point(along, 0., -OUT);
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
            moisture,
        });
    }
    out.sort_unstable_by(|a, b| b.rank.total_cmp(&a.rank).then(a.seed.cmp(&b.seed)));
    out
}

impl Colony {
    /// All that it ever grows, in the order of its growth.
    fn joints(&self, terrain: &RoomTerrain) -> Vec<Joint> {
        let plan = self.wall.plan();
        let touch = Touch::new(&plan);
        let [x, _, y] = self.wall.point(self.along, 0., -OUT);
        let inward = self.wall.face.signum();
        let way = if self.wall.along_x {
            [0., inward, 0.]
        } else {
            [inward, 0., 0.]
        };
        let ground = |x, y| terrain.surface(x, y).map_or(self.ground, |s| s.0);
        let foot = touch.meet([x, y, self.ground + 0.3], way, 0.6);
        foot.map_or_else(Vec::new, |foot| {
            creep(&touch, &foot, ground, self.seed, JOINTS)
        })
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

#[expect(
    clippy::too_many_arguments,
    reason = "surveyed walls and current vegetation climate"
)]
pub(crate) fn append(
    mesh: &mut Cover,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
    detail: Detail,
    season: Season,
    age: f32,
    humidity: f32,
    scars: &CoverScars,
) {
    let far = match detail {
        Detail::Near => false,
        Detail::Mid => true,
        _ => return,
    };
    let most = if layout.biome == 2 { 3 } else { 2 };
    for colony in colonies(ctx, layout, terrain).into_iter().take(most) {
        let joints = colony.joints(terrain);
        let [x, _, z] = colony.wall.point(colony.along, 0., -OUT);
        let char = scars.at([x, z]).char;
        let moist = 0.45 * humidity + 0.55 * colony.moisture;
        let grown = (0.5 + 0.35 * age + 0.15 * moist) * (1. - 0.5 * char);
        let grown = (grown.clamp(0., 1.) * joints.len() as f32) as u32;
        // The others lose theirs in winter, and fire takes them from all.
        let bare = char > 0.7 || season == Season::Winter && colony.species != Species::Ivy;
        let there = |joint: &Joint| clear(layout, joint.at[0], joint.at[1]);
        let mut patch = creeper_mesh(&joints, 0..grown, !bare, far, there);
        seasonal_color(&mut patch, colony.species, season);
        mesh.append(patch);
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
        if crate::architecture::natural_wall(ctx, &piece) {
            continue;
        }
        let Some(wall) = Wall::from_piece(&piece) else {
            continue;
        };
        let key = grid::mix(seed, 0x7c, piece.x.round() as i32, piece.y.round() as i32);
        let along = wall.center + (chance(key, 24) * 2. - 1.) * (wall.half_length - 2.1);
        let [x, _, z] = wall.point(along, 0., -OUT);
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
        let [x, _, z] = wall.point(along, 0., -OUT);
        let scar = scars.at([x, z]);
        let recovery = (1. - scar.char * 1.2).max(0.);
        if recovery <= 0.01 {
            continue;
        }
        // Species is established by the permanent substrate and shade,
        // while weather changes the moisture of that same living surface.
        let niche =
            (0.76 * moisture + 0.20 * wall.shade() + 0.04 * chance(key, 0x57)).clamp(0., 1.);
        let profile = if niche > 0.49 {
            (key % 3) as u8
        } else {
            (3 + key % 3) as u8
        };
        let wetness = (0.52 * moisture + 0.48 * humidity + 0.12 * wall.shade()).clamp(0., 1.);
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
        for cell in &mut colony.cells {
            cell.species = profile;
        }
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
        // Reconstruct perennial coverage from the local niche and age.
        // A single shower changes pigment, not the colony's occupied cells.
        let substrate = (0.42 + 0.45 * niche + 0.08 * wall.shade()).clamp(0., 1.);
        let iterations = ((5. + 28. * age.clamp(0., 1.)) * recovery).round() as usize;
        for _ in 0..iterations {
            colony.advance(0.65, substrate);
        }
        for cell in &mut colony.cells {
            cell.moisture = if season == Season::Winter {
                wetness * 0.83
            } else {
                wetness
            };
        }
        let share = remaining.min(budget / limit + budget / 6);
        let mut patch = colony.mesh(level, key);
        if patch.triangle_count() > share {
            patch = colony.mesh(Detail::Stand, key);
        }
        if cap && season == Season::Winter {
            // Frost collects on the sky-facing mat. Vertical sheltered
            // patches preserve their living winter color beneath the rim.
            let frost = 0.10 + 0.18 * humidity;
            for color in patch.colors.as_chunks_mut::<3>().0 {
                for (v, pale) in color.iter_mut().zip([0.75, 0.82, 0.86]) {
                    *v += (pale - *v) * frost;
                }
            }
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
            0.9,
            0.8,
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
        // Only the chart of a leaf is moved, by its number and its shape.
        for (uv, &map) in cover.texcoords.as_chunks::<2>().0.iter().zip(&cover.maps) {
            let leaf = map == PlantTexture::Leaf;
            assert!(leaf || matches!(map, PlantTexture::Stem | PlantTexture::Fruit));
            assert_eq!(leaf, uv[1] >= 2.);
            assert!(leaf || uv.iter().all(|v| (0. ..=1.).contains(v)));
        }
        for &[x, y, z] in vertices {
            assert!(y.is_finite());
            assert!(
                walls.iter().any(|w| {
                    let (along, transverse) = if w.along_x { (x, z) } else { (z, x) };
                    (transverse - w.face).abs() < WALL_THICKNESS + 0.45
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
    fn creepers_keep_their_wood_when_they_lose_their_leaves() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let (layout, ground) = (pit_room(&ctx), terrain(&ctx));
        let wood = |cover: &Cover| {
            let all = cover.positions.as_chunks::<3>().0.iter().zip(&cover.organs);
            let wood = all.filter(|(_, organ)| **organ == Organ::Stem);
            wood.map(|(p, _)| *p).collect::<Vec<_>>()
        };
        let of = |season| mesh(&ctx, &layout, &ground, Detail::Near, season);
        let (summer, winter) = (of(Season::Summer), of(Season::Winter));
        assert!(!wood(&summer).is_empty());
        assert_eq!(wood(&summer), wood(&winter));
        let leaves = |cover: &Cover| cover.organs.iter().filter(|o| **o == Organ::Leaf).count();
        let evergreen = colonies(&ctx, &layout, &ground)
            .iter()
            .take(3)
            .filter(|c| c.species == Species::Ivy)
            .count();
        assert_eq!(leaves(&winter) > 0, evergreen > 0);
        assert!(leaves(&winter) <= leaves(&summer));
    }

    #[test]
    fn surface_colonies_follow_real_stone_and_grow_in_seed_order() {
        let mut found = false;
        let mut weather_tint = false;
        for (x, y) in [(0, 0), (-1, -2), (1, 0), (3, 4), (-3, -1)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let build = |age, humidity, scars: &CoverScars| {
                let mut cover = Cover::default();
                append_surface_colonies(
                    &mut cover,
                    &ctx,
                    &layout,
                    &ground,
                    Detail::Near,
                    Season::Summer,
                    humidity,
                    age,
                    scars,
                );
                cover
            };
            let clear = CoverScars::default();
            let young = build(0., 0.9, &clear);
            let mature = build(1., 0.9, &clear);
            assert_eq!(mature, build(1., 0.9, &clear));
            let dry = build(1., 0.05, &clear);
            assert_eq!(mature.positions, dry.positions);
            assert_eq!(mature.indices, dry.indices);
            weather_tint |= mature.colors != dry.colors;
            let burnt = CoverScars::from_woodland(&"_".repeat(100));
            assert_eq!(build(1., 0.9, &burnt), Cover::default());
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
                .filter(|p| !crate::architecture::natural_wall(&ctx, p))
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
        assert!(weather_tint);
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
                .filter(|p| crate::architecture::natural_wall(&ctx, p))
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
                assert!(!on_rock(c.wall.point(c.along, c.ground, 0.)));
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
            let counts = [&near, &mid].map(Cover::triangle_count);
            assert!(counts[0] <= 14_000 && counts[1] <= 9000, "{counts:?}");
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
    fn creepers_start_at_the_surveyed_bank_and_omit_openings() {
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
            let joints = colony.joints(&ground);
            assert!(joints.len() > 100, "{}", joints.len());
            let [x, y, z] = joints[0].at;
            let low = ground.surface(x, y).unwrap().0;
            assert!((z - low).abs() < 0.15, "{z} {low}");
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
