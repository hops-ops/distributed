//! The water mesh clips a level free surface against the very same bed
//! that the room worker and prediction step use for walking and raycasts.
//! Regional noise supplies the sea exposure and flow, never a second bed.
pub(crate) mod shore;
use distributed_game_world::water::WaterSample;
use game_sim::{
    arena::HALF,
    mobpit::{
        drainage::{survey, survey_square, BASIN},
        PitRoomContext, RoomTerrain, ROOM_SIZE,
    },
};

fn hydrology(ctx: &PitRoomContext, x: f32, y: f32) -> WaterSample {
    survey(ctx.seed, (ctx.x, ctx.y), x, y)
}

/// Signed depth above the collision floor. A hole cannot carry water.
pub(crate) fn water_depth(ground: f32) -> f32 {
    if ground < -100. {
        -3.
    } else {
        BASIN.depth_above(ground)
    }
}

/// Pool packets can carry heads from bedrock up to zero metres. Keep that
/// entire range in the grid sheet's bounds even when the pool is still dry.
pub(crate) fn pool_height_margin() -> f64 {
    -f64::from(BASIN.level())
}

/// Vertex heads for a moving shoreline, in biased millimetres. The outer
/// row belongs to the next room. Zero leaves a vertex on the tidal sheet.
/// A dry corner should sit below both the bed and the adjacent water.
/// Raising it to the old tide would stretch the pool up a steep bank.
pub(crate) fn pool_heights(
    terrain: &RoomTerrain,
    pools: &game_sim::mobpit::earth::Pools,
) -> Vec<u16> {
    const SIDE: usize = 81;
    let nx = usize::from(terrain.nx);
    let margin = (nx - SIDE) / 2;
    let visible = margin..margin + SIDE;
    let index = |x: usize, y: usize| (x - margin) + (y - margin) * SIDE;
    let code = |h: f32| ((h * 1000.).round() + 16384.).clamp(1., 65535.) as u16;
    let mut levels = vec![0; SIDE * SIDE];
    let high = BASIN.level() + distributed_game_world::ecology::MAX_RISE;
    for (i, surface) in pools.posts() {
        let (x, y) = (i % nx, i / nx);
        if !visible.contains(&x) || !visible.contains(&y) {
            continue;
        }
        let k = index(x, y);
        let Some(h) = surface else {
            levels[k] = code(terrain.heights[i] - 0.012);
            continue;
        };
        levels[k] = code(h);
    }
    // Use the matching terrain diagonal. Apply the apron after all posts
    // are present, so the chosen head is independent of traversal order.
    for (i, surface) in pools.posts() {
        let Some(h) = surface else { continue };
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1)] {
            let x = (i % nx).wrapping_add_signed(dx);
            let y = (i / nx).wrapping_add_signed(dy);
            if !visible.contains(&x) || !visible.contains(&y) {
                continue;
            }
            let next = &mut levels[index(x, y)];
            let bed = terrain.heights[x + y * nx];
            if *next == 0 && bed >= high {
                *next = code(h.min(bed - 0.012));
            } else if *next != 0 && *next <= code(bed) {
                *next = (*next).min(code(h));
            }
        }
    }
    levels
}

/// Clipped water triangles in room coordinates. Both shaders supply the
/// level, so Y stores depth. Grid UVs hold persistent wave phase. Habitats
/// uses those same two floats for open-water influence and channel flow.
#[derive(Default, PartialEq)]
pub(crate) struct Water {
    pub positions: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    water: WaterSample,
}

impl Vertex {
    // The edge of a water triangle is where its signed depth reaches zero.
    fn shore(self, other: Self, limit: f32) -> Self {
        let t = (self.water.depth - limit) / (self.water.depth - other.water.depth);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            water: WaterSample {
                depth: limit,
                sea: mix(self.water.sea, other.water.sea),
                flow: mix(self.water.flow, other.water.flow),
            },
        }
    }
}

/// One refractive draw for the visible tiles. The water level is a uniform,
/// so the middle component holds signed depth. Exposure and flow occupy
/// the two UV components. The vertex program recovers the unwrapped phase
/// from the batch origin before displacing the surface.
pub(crate) struct Sheet {
    pub positions: Vec<f32>,
    pub climate: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Sheet {
    pub(crate) fn batch<'a>(tiles: impl Iterator<Item = &'a Water>) -> Self {
        let (n, indices) = tiles.fold((0, 0), |(n, i), tile| {
            (n + tile.positions.len() / 3, i + tile.indices.len())
        });
        Self {
            positions: Vec::with_capacity(3 * n),
            climate: Vec::with_capacity(2 * n),
            indices: Vec::with_capacity(indices),
        }
    }

    pub fn append(&mut self, tile: &Water, dx: i32, dy: i32) {
        let shift = (self.positions.len() / 3) as u32;
        for &[x, depth, y] in tile.positions.as_chunks::<3>().0 {
            self.positions
                .extend([x + dx as f32 * ROOM_SIZE, depth, y + dy as f32 * ROOM_SIZE]);
        }
        self.climate.extend_from_slice(&tile.uvs);
        self.indices.extend(tile.indices.iter().map(|i| *i + shift));
    }
}

impl Water {
    fn point(&mut self, vertex: Vertex, grid: Option<&PitRoomContext>) -> u32 {
        let index = (self.positions.len() / 3) as u32;
        self.positions
            .extend([vertex.x, vertex.water.depth, vertex.y]);
        self.uvs.extend(match grid {
            Some(ctx) => phase(ctx, vertex.x, vertex.y),
            None => [vertex.water.sea, vertex.water.flow],
        });
        index
    }

    fn triangle(
        &mut self,
        triangle: [(Vertex, Option<u32>); 3],
        limit: f32,
        edge_ids: [usize; 3],
        cuts: &mut [u32],
        grid: Option<&PitRoomContext>,
    ) {
        // Clip against the shoreline. Fully wet grid triangles reuse the
        // sampled vertices; only the contour adds extra vertices.
        if let [(.., Some(a)), (.., Some(b)), (.., Some(c))] = triangle {
            self.indices.extend([a, b, c]);
            return;
        }
        let mut polygon = [0; 4];
        let mut count = 0;
        for i in 0..3 {
            let (a, ai) = triangle[i];
            let (b, bi) = triangle[(i + 1) % 3];
            if let Some(index) = ai {
                polygon[count] = index;
                count += 1;
            }
            if ai.is_some() != bi.is_some() {
                let cut = &mut cuts[edge_ids[i]];
                if *cut == u32::MAX {
                    // Always interpolate wet to dry. Adjacent rooms can
                    // visit a common edge in opposite winding orders.
                    let point = if ai.is_some() {
                        a.shore(b, limit)
                    } else {
                        b.shore(a, limit)
                    };
                    *cut = self.point(point, grid);
                }
                polygon[count] = *cut;
                count += 1;
            }
        }
        for i in 1..count.saturating_sub(1) {
            self.indices
                .extend([polygon[0], polygon[i], polygon[i + 1]]);
        }
    }
}

pub(crate) fn build_with_shore(ctx: &PitRoomContext, terrain: &RoomTerrain, moving: bool) -> Water {
    // Include the high-water envelope and the maximum breaking bore.
    // No per-frame retriangulation is needed as the shoreline advances.
    build_inner(
        ctx,
        terrain,
        -0.12 - distributed_game_world::ecology::MAX_RISE,
        moving,
    )
}

pub(crate) fn build_surface(ctx: &PitRoomContext, terrain: &RoomTerrain, moving: bool) -> Water {
    build_inner(ctx, terrain, 0., moving)
}

fn build_inner(ctx: &PitRoomContext, terrain: &RoomTerrain, limit: f32, moving: bool) -> Water {
    let mut mesh = Water::default();
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    if terrain.cell <= 0.0 || nx < 2 || ny < 2 || terrain.heights.len() < nx * ny {
        return mesh;
    }
    let bounds = |min: f32, count: usize| {
        let sample = |p: f32| {
            ((p - min) / terrain.cell)
                .round()
                .clamp(0.0, (count - 1) as f32) as usize
        };
        (sample(-HALF), sample(HALF))
    };
    let (x0, x1) = bounds(terrain.min_x, nx);
    let (y0, y1) = bounds(terrain.min_y, ny);
    let width = x1 - x0 + 1;
    let vertices = width * (y1 - y0 + 1);
    let grid_ctx = (limit == 0.).then_some(ctx);
    let limit = if moving && grid_ctx.is_some() {
        -distributed_game_world::ecology::MAX_RISE
    } else {
        limit
    };
    // A linear pass through the heights is cheaper than building the
    // coastal survey and clipping table on dry land or the open sea.
    let mut wet = 0;
    for row in y0..=y1 {
        let start = row * nx + x0;
        for &ground in &terrain.heights[start..start + width] {
            wet += usize::from(water_depth(ground) > limit);
        }
    }
    if wet == 0 {
        return mesh;
    }
    let full = wet == vertices;
    // A contour usually crosses two edges of a cell. Leave some room
    // for cuts so the first bank doesn't double both allocations.
    let capacity = if full { wet } else { wet + width * 4 };
    mesh.positions.reserve_exact(capacity * 3);
    mesh.uvs.reserve_exact(capacity * 2);
    // Square heightfields and the separate shore simulation use the same
    // regional noise as the simulation's point queries. Keep irregular fields
    // on the point path and the depth-only Grid view free of survey work.
    let axis =
        (grid_ctx.is_none() && x0 == y0 && x1 == y1 && terrain.min_x == terrain.min_y).then(|| {
            (x0..=x1)
                .map(|i| terrain.min_x + i as f32 * terrain.cell)
                .collect::<Vec<_>>()
        });
    let grid = axis
        .as_deref()
        .map(|axis| survey_square(ctx.seed, (ctx.x, ctx.y), axis));
    let vertex = |col: usize, row: usize, depth: f32| {
        let x = terrain.min_x + col as f32 * terrain.cell;
        let y = terrain.min_y + row as f32 * terrain.cell;
        // The grid view only shades the column depth. Skip regional
        // current and exposure noise for the entire 5x5 room window.
        let mut water = if let Some(grid) = &grid {
            grid(col - x0, row - y0)
        } else if grid_ctx.is_none() {
            hydrology(ctx, x, y)
        } else {
            WaterSample {
                depth,
                sea: 0.,
                flow: 0.,
            }
        };
        water.depth = depth;
        Vertex { x, y, water }
    };
    // The interior only needs an index. Reconstruct the four samples
    // of a mixed cell along the shore instead of caching a full Vertex
    // for every dry and wet point.
    let mut samples = Vec::with_capacity(if full { 0 } else { vertices });
    for row in y0..=y1 {
        for col in x0..=x1 {
            let depth = water_depth(terrain.heights[row * nx + col]);
            let index = (depth > limit).then(|| mesh.point(vertex(col, row, depth), grid_ctx));
            if !full {
                samples.push(index);
            }
        }
    }
    // An entirely flooded tile has no contour and no holes. Reuse exactly
    // the terrain winding without building an edge-intersection table.
    if full {
        mesh.indices.reserve_exact((x1 - x0) * (y1 - y0) * 6);
        let w = width as u32;
        for row in 0..y1 - y0 {
            for col in 0..x1 - x0 {
                let a = (row * width + col) as u32;
                mesh.indices
                    .extend([a, a + w + 1, a + 1, a, a + w, a + w + 1]);
            }
        }
        return mesh;
    }
    mesh.indices.reserve_exact(capacity * 6);
    // Each survey point owns the cuts on its east, north and diagonal
    // segments. Two incident triangles reuse the exact same cut index.
    // A static shore shares intersections along edges. A moving shore
    // instead shares the high corner itself. Clipping it at the old datum
    // and snapping that new vertex to the nearest post creates floating
    // triangles after drawdown.
    let mut cuts = vec![u32::MAX; samples.len() * if moving { 1 } else { 3 }];
    for row in 0..y1 - y0 {
        for col in 0..x1 - x0 {
            let i = row * width + col;
            let corners = [i, i + 1, i + width, i + width + 1];
            // Most cells are wholly wet or wholly dry. Only fetch the
            // interpolation data and edge cuts along the actual shoreline.
            match corners.map(|k| samples[k]) {
                [None, None, None, None] => continue,
                [Some(a), Some(b), Some(c), Some(d)] => {
                    mesh.indices.extend([a, d, b, a, c, d]);
                    continue;
                }
                _ => {}
            }
            let x = col + x0;
            let y = row + y0;
            let coords = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let ground = coords.map(|(x, y)| terrain.heights[y * nx + x]);
            if ground.iter().any(|&h| h < -100.) {
                continue;
            }
            if moving {
                let [a, b, c, d] = [0, 1, 2, 3].map(|k| {
                    let i = corners[k];
                    samples[i].unwrap_or_else(|| {
                        if cuts[i] == u32::MAX {
                            let (x, y) = coords[k];
                            cuts[i] = mesh.point(vertex(x, y, water_depth(ground[k])), grid_ctx);
                        }
                        cuts[i]
                    })
                });
                mesh.indices.extend([a, d, b, a, c, d]);
                continue;
            }
            let [a, b, c, d] = [0, 1, 2, 3].map(|k| {
                let (x, y) = coords[k];
                (vertex(x, y, water_depth(ground[k])), samples[corners[k]])
            });
            let east = i * 3;
            let north = east + 1;
            let diagonal = east + 2;
            mesh.triangle(
                [a, d, b],
                limit,
                [diagonal, north + 3, east],
                &mut cuts,
                grid_ctx,
            );
            mesh.triangle(
                [a, c, d],
                limit,
                [north, east + width * 3, diagonal],
                &mut cuts,
                grid_ctx,
            );
        }
    }
    mesh
}

/// Persistent room phase, including negative and very distant room coordinates.
pub(crate) fn phase(ctx: &PitRoomContext, x: f32, y: f32) -> [f32; 2] {
    let at = |room: i32, p: f32| room.rem_euclid(32) as f32 + (p + HALF) / ROOM_SIZE;
    [at(ctx.x, x), at(ctx.y, y)]
}

/// Signed bed and current for a room's wet-shore simulation. A high value
/// for the bed keeps the holes, stairs and stone collision geometry dry.
pub(crate) fn shore_field(
    ctx: &PitRoomContext,
    terrain: &RoomTerrain,
    size: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut bed = Vec::with_capacity(size * size);
    let mut current = Vec::with_capacity(size * size);
    let axis: Vec<_> = (0..size)
        .map(|i| (i as f32 + 0.5) * ROOM_SIZE / size as f32 - HALF)
        .collect();
    let grid = survey_square(ctx.seed, (ctx.x, ctx.y), &axis);
    for (iy, &y) in axis.iter().enumerate() {
        for (ix, &x) in axis.iter().enumerate() {
            let sample = grid(ix, iy);
            let h = terrain.surface(x, y).map_or(3., |(height, _)| height);
            let depth = water_depth(h);
            bed.push(-depth);
            current.push(sample.flow);
        }
    }
    (bed, current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn pool_bounds_cover_the_highest_supported_head() {
        use game_sim::mobpit::earth::Pools;
        let packet = [0, 0, 1, 0, 0];
        let pools = Pools::unpack(&packet).unwrap();
        let top = pools.posts().next().unwrap().1.unwrap();
        assert_eq!(
            f64::from(BASIN.level()) + pool_height_margin(),
            f64::from(top)
        );
        assert!(Pools::unpack(&[0, 0, 1, 1, 0]).is_none());
    }

    #[test]
    fn a_drained_roof_corner_uses_the_slab_top_when_meeting_its_wet_neighbour() {
        use game_sim::mobpit::earth::{DryCuts, Excavation, Pools};
        let mut field = RoomTerrain {
            min_x: -22.,
            min_y: -22.,
            cell: 0.5,
            nx: 89,
            ny: 89,
            heights: vec![0.; 89 * 89],
        };
        let p = 44 * 89 + 44;
        field.heights[p] = -0.9;
        field.heights[p + 1] = -1.;
        // A 36-layer drive under a two-layer roof at each post.
        let mut cuts = vec![254, 255];
        cuts.extend((p as u16).to_le_bytes());
        cuts.extend([2, 0x80 | 36, 0x82, 0, 0x80 | 36, 0x82, 0]);
        let cuts = Excavation::unpack(&cuts).unwrap();
        let terrain = cuts.surface(&field);
        let mut dry = DryCuts::survey(&cuts, &field.heights);
        let mut packet = Vec::from((p as u16).to_le_bytes());
        packet.push(2);
        packet.extend(i16::MIN.to_le_bytes());
        packet.extend((-950i16).to_le_bytes());
        dry.set_pools(Pools::unpack(&packet).unwrap());
        let bed = dry.water_bed(&terrain);
        let levels = pool_heights(&bed, dry.pools());
        let centre = 40 * 81 + 40;
        assert!(terrain.heights[p] < -4.);
        assert!((bed.heights[p] + 0.9).abs() < 0.001);
        assert_eq!(levels[centre], 16384 - 950);
        assert_eq!(levels[centre + 1], 16384 - 950);
    }

    #[test]
    fn a_draining_bank_keeps_whole_triangles_and_meets_the_new_waterline() {
        use game_sim::mobpit::earth::Pools;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: 0,
        };
        let mut field = RoomTerrain {
            min_x: -22.,
            min_y: -22.,
            cell: 0.5,
            nx: 89,
            ny: 89,
            heights: vec![0.; 89 * 89],
        };
        let p = 44 * 89 + 44;
        field.heights[p - 1] = -0.63;
        field.heights[p] = -2.9;
        field.heights[p + 1] = -3.1;
        let packet = |height: i16| {
            let mut bytes = Vec::from(((p - 1) as u16).to_le_bytes());
            bytes.push(3);
            for h in [i16::MIN, height, i16::MIN] {
                bytes.extend(h.to_le_bytes());
            }
            Pools::unpack(&bytes).unwrap()
        };
        let wet = packet(-2100);
        let lower = packet(-2330);
        assert!(wet.same_footprint(&lower));
        assert!(!wet.same_footprint(&Pools::default()));
        let centre = 40 * 81 + 40;
        for (sample, height) in [(&wet, 2100), (&lower, 2330)] {
            let levels = pool_heights(&field, sample);
            // Raised, dry and natural corners follow the waterline. The
            // deep dry front stays just below the bed until water reaches it.
            for k in [centre - 1, centre, centre + 81, centre - 81] {
                assert_eq!(levels[k], 16384 - height);
            }
            assert_eq!(levels[centre + 1], 16384 - 3112);
            assert_eq!(levels[centre + 2], 0);
        }
        for mesh in [
            build_surface(&ctx, &field, true),
            build_with_shore(&ctx, &field, true),
        ] {
            assert!(!mesh.indices.is_empty());
            for &[x, depth, y] in mesh.positions.as_chunks::<3>().0 {
                assert_eq!((x * 2.).fract(), 0.);
                assert_eq!((y * 2.).fract(), 0.);
                let post = (x * 2. + 44.) as usize + (y * 2. + 44.) as usize * 89;
                assert_eq!(depth, water_depth(field.heights[post]));
            }
        }
    }

    #[test]
    fn uniform_tiles_skip_clipping_and_keep_the_terrain_diagonal() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 6,
            y: 8,
        };
        let mut field = RoomTerrain {
            min_x: -1.,
            min_y: -1.,
            cell: 1.,
            nx: 3,
            ny: 3,
            heights: vec![BASIN.level() - 1.; 9],
        };
        let expected = crate::terrain_mesh::visible_terrain(&field).indices;
        let grid = build_surface(&ctx, &field, false);
        let connected = build_with_shore(&ctx, &field, false);
        assert_eq!(grid.indices, expected);
        assert_eq!(connected.indices, expected);
        assert_eq!(grid.uvs.len(), 18);
        assert_eq!(connected.uvs.len(), 18);
        for (i, &[x, depth, y]) in grid.positions.as_chunks::<3>().0.iter().enumerate() {
            assert_eq!(depth, 1.);
            assert_eq!(grid.uvs.as_chunks::<2>().0[i], phase(&ctx, x, y));
            let sample = hydrology(&ctx, x, y);
            assert_eq!(
                connected.uvs.as_chunks::<2>().0[i],
                [sample.sea, sample.flow]
            );
        }
        field.heights.fill(5.);
        assert!(build_surface(&ctx, &field, false).indices.is_empty());
        assert!(build_with_shore(&ctx, &field, false).indices.is_empty());
    }

    #[test]
    fn neighboring_triangles_weld_the_intersection_of_their_shared_diagonal() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut bed = terrain(&ctx);
        bed.min_x = -HALF;
        bed.min_y = -HALF;
        bed.cell = ROOM_SIZE;
        bed.nx = 2;
        bed.ny = 2;
        let level = BASIN.level();
        bed.heights = vec![level - 0.2, level + 0.2, level + 0.2, level + 0.2];
        let mesh = build_surface(&ctx, &bed, false);
        assert_eq!(mesh.positions.len(), 4 * 3);
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.indices[1], mesh.indices[5]);
        let i = mesh.indices[1] as usize;
        assert!(mesh.positions[i * 3].abs() < 0.0001 && mesh.positions[i * 3 + 2].abs() < 0.0001);
    }

    #[test]
    fn a_rebased_surface_preserves_depth_and_phase_at_the_flooded_threshold() {
        let mut merged = Sheet::batch(std::iter::empty());
        let mut side = Vec::new();
        for x in -1..=0 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y: -2,
            };
            let water = build_with_shore(&ctx, &terrain(&ctx), false);
            let start = merged.positions.len() / 3;
            let first = merged.indices.len();
            merged.append(&water, x, 0);
            let end = merged.positions.len() / 3;
            assert!(merged.indices[first..]
                .iter()
                .all(|i| (start..end).contains(&(*i as usize))));
            let origin = phase(&PitRoomContext { x: 0, ..ctx }, 0., 0.);
            for i in start..end {
                let local = i - start;
                assert_eq!(merged.positions[i * 3 + 1], water.positions[local * 3 + 1]);
                assert_eq!(&merged.climate[i * 2..][..2], &water.uvs[local * 2..][..2]);
                // Mirrors the shader. Interpolation must span the short
                // distance across -1/0 even if phases differ by one period.
                for (axis, offset) in [(0, 0), (1, 2)] {
                    let projected = origin[axis] + merged.positions[i * 3 + offset] / ROOM_SIZE;
                    let old = phase(
                        &ctx,
                        water.positions[local * 3],
                        water.positions[local * 3 + 2],
                    )[axis];
                    let delta = projected - old;
                    assert!((delta - (delta / 32.).round() * 32.).abs() <= 4e-6);
                }
            }
            let seam = (start..end)
                .find(|i| {
                    let xyz = &merged.positions[i * 3..i * 3 + 3];
                    xyz[0] == -HALF && xyz[2] == 0.
                })
                .expect("channel meets the east and west entrances");
            let d = merged.positions[seam * 3 + 1];
            assert!(d > 0.1);
            side.push([
                d,
                origin[0] + merged.positions[seam * 3] / ROOM_SIZE,
                origin[1] + merged.positions[seam * 3 + 2] / ROOM_SIZE,
            ]);
        }
        assert_eq!(side[0], side[1]);
    }

    #[test]
    fn water_table_matches_adjacent_rooms_even_far_from_the_origin() {
        for (x, y) in [(0, 0), (-1, -2), (-987654, 999998)] {
            let current = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let east = PitRoomContext {
                x: x + 1,
                ..current
            };
            let north = PitRoomContext {
                y: y + 1,
                ..current
            };
            for i in 0..=80 {
                let p = i as f32 * 0.5 - HALF;
                assert_eq!(
                    hydrology(&current, HALF, p).depth,
                    hydrology(&east, -HALF, p).depth
                );
                assert_eq!(
                    hydrology(&current, p, HALF).depth,
                    hydrology(&north, p, -HALF).depth
                );
            }
        }
    }

    #[test]
    fn reference_rooms_have_wadeable_water_and_dry_ground() {
        for (x, y) in [(0, 0), (-1, -2)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let terrain = terrain(&ctx);
            let mesh = build_surface(&ctx, &terrain, false);
            assert!(mesh.indices.len() > 250, "no substantial water in {x}.{y}");
            assert!(mesh.indices.len() < 6 * 80 * 80, "arena flooded in {x}.{y}");
            assert_eq!(mesh.positions.len() / 3, mesh.uvs.len() / 2);
            assert!(mesh
                .indices
                .iter()
                .all(|&i| i < (mesh.positions.len() / 3) as u32));
            for ([x, depth, y], uv) in mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mesh.uvs.as_chunks::<2>().0)
            {
                assert!(x.abs() <= HALF && y.abs() <= HALF);
                assert!((0.0..=BASIN.depth + 1e-5).contains(depth));
                assert_eq!(*uv, phase(&ctx, *x, *y));
            }
        }
    }

    #[test]
    fn extended_water_grid_contains_shore_banks_and_avoids_trenches() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let terrain = terrain(&ctx);
        let dry = build_surface(&ctx, &terrain, false);
        let extended = build_with_shore(&ctx, &terrain, false);
        assert!(extended.indices.len() >= dry.indices.len());
        assert!(extended
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[1] < 0.));
        assert_eq!(extended.uvs.len() / 2, extended.positions.len() / 3);
        let (bed, current) = shore_field(&ctx, &terrain, 40);
        assert_eq!(bed.len(), 1600);
        assert_eq!(current.len(), bed.len());
        assert!(bed.iter().any(|h| *h < 0.) && bed.iter().any(|h| *h > 0.));
        for (x, y) in [(0, 0), (1, -2), (-3, -1), (3, 4)] {
            let ctx = PitRoomContext { x, y, ..ctx };
            let terrain = game_sim::mobpit::terrain(&ctx);
            let layout = pit_room(&ctx);
            let mesh = build_with_shore(&ctx, &terrain, false);
            for tri in mesh.indices.as_chunks::<3>().0 {
                let points = tri.map(|i| &mesh.positions[i as usize * 3..][..3]);
                let x = (points[0][0] + points[1][0] + points[2][0]) / 3.;
                let y = (points[0][2] + points[1][2] + points[2][2]) / 3.;
                assert!(layout
                    .holes
                    .iter()
                    .all(|h| x < h.x0 || x > h.x1 || y < h.y0 || y > h.y1));
            }
        }
    }

    #[test]
    fn open_sea_occurs_over_contiguous_landscapes() {
        let mut ocean = 0;
        for y in -16..=16 {
            for x in -16..=16 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                if hydrology(&ctx, 8.0, 8.0).sea > 0.8
                    && hydrology(&PitRoomContext { x: x + 1, ..ctx }, 8.0, 8.0).sea > 0.8
                {
                    ocean += 1;
                }
            }
        }
        assert!(ocean > 40);
    }
}
