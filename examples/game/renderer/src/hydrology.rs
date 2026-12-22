//! Seeded visual hydrology on the existing playable heightfield. Coastlines
//! are contours of continental elevation, rivers follow a meandering drainage
//! band and rain collects in smaller basins. The fields are sampled in the
//! world's integer room lattice, so they survive streaming and origin shifts.
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, ROOM_SIZE},
};

use distributed_game_world::water::{self, WaterSample};

fn hydrology(ctx: &PitRoomContext, x: f32, y: f32) -> WaterSample {
    let cell = (ctx.x, ctx.y);
    let axis = |p| (p + HALF) * (grid::CELL / ROOM_SIZE);
    let local = (axis(x), axis(y));
    let n = |salt, spacing| grid::noise(ctx.seed, salt, cell, local, spacing);
    let mut water = water::sample(n);
    // A landing by every doorway, plus a dry patch around the room's centre.
    // The doorway mask matches on both sides of the room cut.
    let edge = x.abs().max(y.abs());
    let landing = ((HALF - 5.0 - edge).max(x.abs().min(y.abs()) - DOOR_HALF) - 0.3) * 0.22;
    let centre = ((x * x + y * y).sqrt() - 1.9) * 0.25;
    water.depth = water.depth.min(landing).min(centre).clamp(-0.65, 0.48);
    water
}

/// Signed visual water depth in metres. Negative depths also describe the
/// damp shoreline left exposed immediately beyond the waterline.
pub(crate) fn water_depth(ctx: &PitRoomContext, x: f32, y: f32) -> f32 {
    hydrology(ctx, x, y).depth
}

/// A batch of upward-facing, clipped water triangles in room coordinates.
/// UVs identify their persistent wave phase. RGB stores depth, open-water
/// influence and channel flow, interpolated independently in the shader.
#[derive(Default)]
pub(crate) struct Water {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    ground: f32,
    water: WaterSample,
}

impl Vertex {
    // The edge of a water triangle is where its signed depth reaches zero.
    fn shore(self, other: Self) -> Self {
        let t = self.water.depth / (self.water.depth - other.water.depth);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            ground: mix(self.ground, other.ground),
            water: WaterSample {
                depth: 0.0,
                sea: mix(self.water.sea, other.water.sea),
                flow: mix(self.water.flow, other.water.flow),
            },
        }
    }
}

impl Water {
    fn point(&mut self, ctx: &PitRoomContext, vertex: Vertex) -> u32 {
        let index = (self.positions.len() / 3) as u32;
        let depth = vertex.water.depth.max(0.0);
        // Water is wadeable across the original collision floor. Even the
        // deepest visual water is less than half a metre over that floor.
        self.positions
            .extend([vertex.x, vertex.ground + 0.015 + depth, vertex.y]);
        self.colors
            .extend([depth, vertex.water.sea, vertex.water.flow]);
        // Stable phase in a bounded 32-room period, including far-away rooms.
        let phase = |room: i32, p: f32| room.rem_euclid(32) as f32 + (p + HALF) / ROOM_SIZE;
        self.uvs
            .extend([phase(ctx.x, vertex.x), phase(ctx.y, vertex.y)]);
        index
    }

    fn triangle(&mut self, ctx: &PitRoomContext, triangle: [(Vertex, Option<u32>); 3]) {
        // Clip against the shoreline. Fully wet grid triangles reuse the
        // sampled vertices; only the contour adds extra vertices.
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
                polygon[count] = self.point(ctx, a.shore(b));
                count += 1;
            }
        }
        for i in 1..count.saturating_sub(1) {
            self.indices
                .extend([polygon[0], polygon[i], polygon[i + 1]]);
        }
    }
}

// Use signed clearance to taper around playable geometry. Trenches also
// remove their entire terrain cells below, keeping the abyss easy to read.
fn clearance(layout: &PitRoomLayout, x: f32, y: f32) -> f32 {
    let rectangle =
        |x0: f32, y0: f32, x1: f32, y1: f32| (x0 - x).max(x - x1).max((y0 - y).max(y - y1));
    let mut distance = f32::INFINITY;
    for hole in &layout.holes {
        distance = distance.min(rectangle(hole.x0, hole.y0, hole.x1, hole.y1) - 0.7);
    }
    for ramp in &layout.ramps {
        distance = distance.min(rectangle(ramp.x0, ramp.y0, ramp.x1, ramp.y1) - 0.25);
    }
    for platform in &layout.platforms {
        distance =
            distance.min(rectangle(platform.x0, platform.y0, platform.x1, platform.y1) - 0.25);
    }
    for obstacle in &layout.obstacles {
        distance =
            distance.min(((x - obstacle.x).powi(2) + (y - obstacle.y).powi(2)).sqrt() - obstacle.r);
    }
    distance * 0.55
}

pub(crate) fn build(ctx: &PitRoomContext, layout: &PitRoomLayout, terrain: &RoomTerrain) -> Water {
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
    let mut samples = Vec::with_capacity(width * (y1 - y0 + 1));
    for row in y0..=y1 {
        for col in x0..=x1 {
            let x = terrain.min_x + col as f32 * terrain.cell;
            let y = terrain.min_y + row as f32 * terrain.cell;
            let ground = terrain.heights[row * nx + col];
            let mut water = hydrology(ctx, x, y);
            // Hills protrude from the water table into dry islands. The
            // remaining surface follows the terrain gently over low rises.
            water.depth = (water.depth - 0.45 * ground.max(0.0)).min(clearance(layout, x, y));
            let vertex = Vertex {
                x,
                y,
                ground,
                water,
            };
            let index = (ground >= -100.0 && water.depth > 0.0).then(|| mesh.point(ctx, vertex));
            samples.push((vertex, index));
        }
    }
    for row in 0..y1 - y0 {
        for col in 0..x1 - x0 {
            let i = row * width + col;
            let [a, b, c, d] = [i, i + 1, i + width, i + width + 1].map(|i| samples[i]);
            if [a, b, c, d].iter().any(|v| v.0.ground < -100.0) {
                continue;
            }
            // Keep the same diagonal as terrain_mesh, so clipping is exact
            // over the rendered floor and no triangle can bridge a hole.
            mesh.triangle(ctx, [a, d, b]);
            mesh.triangle(ctx, [a, c, d]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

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
                assert_eq!(water_depth(&current, HALF, p), water_depth(&east, -HALF, p));
                assert_eq!(
                    water_depth(&current, p, HALF),
                    water_depth(&north, p, -HALF)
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
            let layout = pit_room(&ctx);
            let mesh = build(&ctx, &layout, &terrain);
            assert!(mesh.indices.len() > 250, "no substantial water in {x}.{y}");
            assert!(mesh.indices.len() < 6 * 80 * 80, "arena flooded in {x}.{y}");
            assert_eq!(mesh.positions.len(), mesh.colors.len());
            assert_eq!(mesh.positions.len() / 3, mesh.uvs.len() / 2);
            assert!(mesh
                .indices
                .iter()
                .all(|&i| i < (mesh.positions.len() / 3) as u32));
            assert!(water_depth(&ctx, 0.0, 0.0) < 0.0);
            for ([x, _, y], [depth, _, _]) in mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mesh.colors.as_chunks::<3>().0)
            {
                assert!(x.abs() <= HALF && y.abs() <= HALF);
                assert!((0.0..=0.48).contains(depth));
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
