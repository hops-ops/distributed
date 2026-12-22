//! Mob Pit supplies climate and playable-space masks. Geometry stays in room
//! coordinates and inherits the same floating origin as the collision floor.
use crate::hydrology::water_depth;
use distributed_game_world::{ground_cover, variation, Habit, Plant, Site};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{PitRoomContext, PitRoomLayout, RoomTerrain, DOOR_HALF, ROOM_SIZE},
};

type Rgb = [f32; 3];

// Each 40 m room corresponds to one 32 m cell of the simulation's climate grid.
fn site(ctx: &PitRoomContext, x: f32, y: f32) -> Site {
    let cell = (ctx.x, ctx.y);
    let axis = |p| (p + HALF) * (grid::CELL / ROOM_SIZE);
    let local = (axis(x), axis(y));
    let trail = x.abs().min(y.abs());
    let edge = x.abs().max(y.abs());
    let junction = ((edge - HALF + 5.) / 5.).clamp(0., 1.);
    let width = 0.6 + junction * (DOOR_HALF - 0.6);
    let patch = 0.56 * grid::noise(ctx.seed, 148, cell, local, 8)
        + 0.31 * grid::noise(ctx.seed, 149, cell, local, 4)
        + 0.13 * grid::noise(ctx.seed, 151, cell, local, 1);
    Site {
        elevation: grid::height(ctx.seed, cell, local),
        moisture: grid::moisture(ctx.seed, cell, local),
        patch,
        wear: (width + 0.8 - trail + (0.5 - patch) * 0.9).clamp(0., 1.),
    }
}

pub(crate) fn ground_colors(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    positions: &[f32],
) -> Vec<f32> {
    positions
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[x, h, y]| {
            // Bake the contact shade into the same sample as the soil. Taper
            // it at the tile cut so both owners still agree on every seam.
            let mut shade = 0_f32;
            for o in &layout.obstacles {
                let delta = (x - o.x).powi(2) + (y - o.y).powi(2);
                let reach = o.r + 1.1;
                if delta < reach * reach {
                    shade = shade.max((reach - delta.sqrt()).min(1.));
                }
            }
            let edge = (HALF - x.abs().max(y.abs())).clamp(0., 1.);
            let wet = (1. + (water_depth(ctx, x, y) - 0.45 * h.max(0.)) / 0.1).clamp(0., 1.);
            site(ctx, x, y)
                .soil()
                .map(|v| v * (1. - 0.48 * shade * shade * edge) * (1. - 0.32 * wet))
        })
        .collect()
}

// Match the visible mesh's diagonal, including skipped cells bordering holes.
fn surface(t: &RoomTerrain, x: f32, y: f32) -> Option<f32> {
    let u = (x - t.min_x) / t.cell;
    let v = (y - t.min_y) / t.cell;
    let w = usize::from(t.nx);
    let i = v.floor() as usize * w + u.floor() as usize;
    let [a, b, c, d] = [i, i + 1, i + w, i + w + 1].map(|j| t.heights[j]);
    if [a, b, c, d].iter().any(|h| *h < -100.) {
        return None;
    }
    let (u, v) = (u.fract(), v.fract());
    Some(if u > v {
        a + (b - a) * u + (d - b) * v
    } else {
        a + (c - a) * v + (d - c) * u
    })
}

fn reserved(pit: &PitRoomLayout, x: f32, y: f32) -> bool {
    let edge = x.abs().max(y.abs());
    if edge > HALF - 0.9
        || (edge > HALF - 4. && x.abs().min(y.abs()) < DOOR_HALF + 0.45)
        || (x * x + y * y < 3.)
    {
        return true;
    }
    let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
        x >= x0 - 0.5 && x <= x1 + 0.5 && y >= y0 - 0.5 && y <= y1 + 0.5
    };
    pit.holes.iter().any(|h| inside(h.x0, h.y0, h.x1, h.y1))
        || pit.ramps.iter().any(|r| inside(r.x0, r.y0, r.x1, r.y1))
        || pit.platforms.iter().any(|p| inside(p.x0, p.y0, p.x1, p.y1))
        || pit
            .obstacles
            .iter()
            .any(|o| (x - o.x).powi(2) + (y - o.y).powi(2) < (o.r + 0.40).powi(2))
}

pub(crate) fn plants(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Vec<Plant> {
    let mut stand = ground_cover(ctx.seed, [ctx.x, ctx.y], ROOM_SIZE, 54, |x, y| {
        if reserved(layout, x, y) {
            return None;
        }
        let ground = surface(terrain, x, y)?;
        let depth = water_depth(ctx, x, y) - 0.45 * ground.max(0.);
        if depth > 0. {
            return None;
        }
        let mut environment = site(ctx, x, y);
        // Dense ribbons of wet meadow hug the water's edge.
        if depth > -0.045 {
            environment.patch = environment.patch.max(0.83);
        }
        Some((ground, environment))
    });
    for p in &mut stand {
        let [x, ground, y] = p.position;
        let depth = water_depth(ctx, x, y) - 0.45 * ground.max(0.);
        if depth > -0.045 && grid::unit(variation(p.variant ^ 91)) > 0.30 {
            p.habit = Habit::Reed;
            p.height = (p.height * 1.35).clamp(0.8, 1.30);
            p.leaf = [0.40, 0.57, 0.18];
        }
        if p.habit == Habit::Wildflower {
            // A color field creates neighboring stands of the same flower,
            // rather than assigning an unrelated color to every specimen.
            let local = (
                (x + HALF) * grid::CELL / ROOM_SIZE,
                (y + HALF) * grid::CELL / ROOM_SIZE,
            );
            let field = grid::noise(ctx.seed, 159, (ctx.x, ctx.y), local, 4);
            let environment = site(ctx, x, y);
            p.flower = match grid::biome_of(environment.elevation, environment.moisture) {
                0 => {
                    if field < 0.45 {
                        [0.67, 0.51, 1.]
                    } else {
                        [0.94, 0.95, 0.92]
                    }
                }
                1 => {
                    if field < 0.55 {
                        [1., 0.39, 0.10]
                    } else {
                        [1., 0.83, 0.24]
                    }
                }
                2 => {
                    if field < 0.50 {
                        [0.74, 0.29, 0.91]
                    } else {
                        [0.93, 0.70, 0.88]
                    }
                }
                _ => {
                    if field < 0.40 {
                        [0.64, 0.43, 0.96]
                    } else if field < 0.68 {
                        [1., 0.72, 0.08]
                    } else {
                        [0.99, 0.91, 0.83]
                    }
                }
            };
        }
    }
    stand
}

/// A single opaque, double-sided batch per room. UVs carry wind phase and
/// flexibility. The root stays fixed as the blade tips move.
pub(crate) struct Cover {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub wind: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Cover {
    fn point(&mut self, pos: [f32; 3], color: Rgb, phase: f32, flex: f32) {
        self.positions.extend(pos);
        self.colors.extend(color);
        self.wind.extend([phase, flex]);
    }

    // A tapered blade with a shaded root and folded edge. The lean and
    // outward sweep leave the silhouettes broad even in a top-down camera.
    fn leaf(&mut self, root: [f32; 3], angle: f32, shape: [f32; 3], color: Rgb, phase: f32) {
        let [x, y, z] = root;
        let [radius, rise, width] = shape;
        let (s, c) = angle.sin_cos();
        let i = (self.positions.len() / 3) as u32;
        let mid = [
            x + c * radius * 0.38,
            y + rise * 0.78,
            z + s * radius * 0.38,
        ];
        self.point([x, y - 0.02, z], color.map(|v| v * 0.38), phase, 0.);
        self.point(
            [
                mid[0] - s * width,
                mid[1] - width * 0.24,
                mid[2] + c * width,
            ],
            color.map(|v| v * 0.78),
            phase,
            rise * 0.55,
        );
        self.point(
            [
                mid[0] + s * width,
                mid[1] + width * 0.24,
                mid[2] - c * width,
            ],
            color,
            phase,
            rise * 0.55,
        );
        self.point(
            [x + c * radius, y + rise, z + s * radius],
            color.map(|v| v * 1.21),
            phase,
            rise,
        );
        self.indices.extend([i, i + 1, i + 2, i + 1, i + 3, i + 2]);
    }

    fn stalk(
        &mut self,
        root: [f32; 3],
        top: [f32; 3],
        angle: f32,
        width: f32,
        color: Rgb,
        phase: f32,
    ) {
        let [x, y, z] = root;
        let [tx, ty, tz] = top;
        let (s, c) = angle.sin_cos();
        let h = ty - y;
        let i = (self.positions.len() / 3) as u32;
        for side in [-1., 1.] {
            self.point(
                [x + c * width * side, y, z + s * width * side],
                color.map(|v| v * 0.43),
                phase,
                0.,
            );
            self.point(
                [
                    tx + c * width * side * 0.45,
                    ty,
                    tz + s * width * side * 0.45,
                ],
                color,
                phase,
                h,
            );
        }
        self.indices.extend([i, i + 1, i + 2, i + 1, i + 3, i + 2]);
    }

    fn bloom(&mut self, plant: &Plant, phase: f32, angle: f32, scale: f32) {
        let [x, y, z] = plant.position;
        let h = plant.height * scale;
        let (s, c) = angle.sin_cos();
        let top = [x + c * h * 0.28, y + h, z + s * h * 0.28];
        self.stalk(plant.position, top, angle + 1.57, 0.018, plant.leaf, phase);
        let r = h * 0.18;
        let color = plant.flower;
        let center = (self.positions.len() / 3) as u32;
        self.point([top[0], top[1] + 0.025, top[2]], [1., 0.68, 0.12], phase, h);
        for j in 0..5 {
            let (s, c) = (angle + j as f32 * std::f32::consts::TAU / 5.).sin_cos();
            let i = (self.positions.len() / 3) as u32;
            self.point(
                [
                    top[0] + r * (0.68 * c + 0.48 * s),
                    top[1] + r * 0.18,
                    top[2] + r * (0.68 * s - 0.48 * c),
                ],
                color.map(|v| v * 0.84),
                phase,
                h,
            );
            self.point(
                [top[0] + r * c, top[1] + r * 0.4, top[2] + r * s],
                color,
                phase,
                h,
            );
            self.point(
                [
                    top[0] + r * (0.68 * c - 0.48 * s),
                    top[1] + r * 0.18,
                    top[2] + r * (0.68 * s + 0.48 * c),
                ],
                color,
                phase,
                h,
            );
            self.indices
                .extend([center, i, i + 1, center, i + 1, i + 2]);
        }
    }

    fn seedhead(&mut self, plant: &Plant, phase: f32, angle: f32, scale: f32) {
        let [x, y, z] = plant.position;
        let h = plant.height * scale;
        let (s, c) = angle.sin_cos();
        let top = [x + c * h * 0.20, y + h * 0.84, z + s * h * 0.20];
        self.stalk(plant.position, top, angle + 1.57, 0.02, plant.leaf, phase);
        let color = if plant.habit == Habit::Reed {
            [0.66, 0.36, 0.14]
        } else {
            [0.94, 0.71, 0.23]
        };
        let i = (self.positions.len() / 3) as u32;
        self.point(top, color.map(|v| v * 0.68), phase, h);
        for j in 0..4 {
            let (s, c) = (angle + j as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            self.point(
                [
                    top[0] + c * h * 0.08,
                    top[1] + h * 0.12,
                    top[2] + s * h * 0.08,
                ],
                color,
                phase,
                h,
            );
        }
        self.point(
            [
                top[0] + c * h * 0.04,
                top[1] + h * 0.27,
                top[2] + s * h * 0.04,
            ],
            color.map(|v| v * 1.12),
            phase,
            h,
        );
        for j in 0..4 {
            let next = i + 1 + (j + 1) % 4;
            self.indices
                .extend([i, i + 1 + j, next, i + 5, next, i + 1 + j]);
        }
    }

    fn fern(&mut self, plant: &Plant, phase: f32, angle: f32) {
        let [x, y, z] = plant.position;
        let h = plant.height;
        for frond in 0..4 {
            let a = angle + frond as f32 * 2.4;
            let (s, c) = a.sin_cos();
            let r = h * (0.64 + frond as f32 * 0.12);
            let rise = h * (0.80 - frond as f32 * 0.10);
            let along = |t: f32| [x + c * t * r, y + rise * (2.0 * t - t * t), z + s * t * r];
            let first = (self.positions.len() / 3) as u32;
            for j in 0..=3 {
                let t = j as f32 / 3.;
                let at = along(t);
                let w = h * 0.018 * (1. - t);
                for side in [-1., 1.] {
                    self.point(
                        [at[0] - s * w * side, at[1], at[2] + c * w * side],
                        plant.leaf.map(|v| v * (0.45 + t * 0.55)),
                        phase,
                        at[1] - y,
                    );
                }
                if j > 0 {
                    let i = first + (j - 1) * 2;
                    self.indices.extend([i, i + 1, i + 2, i + 1, i + 3, i + 2]);
                }
            }
            for j in 1..=5 {
                let t = j as f32 / 6.;
                let at = along(t);
                let next = along(t + 0.13);
                let w = h * 0.27 * (1. - t * 0.76);
                let i = (self.positions.len() / 3) as u32;
                let col = plant.leaf.map(|v| v * (0.70 + t * 0.55));
                self.point(at, col.map(|v| v * 0.7), phase, at[1] - y);
                self.point(next, col, phase, next[1] - y);
                for side in [-1., 1.] {
                    self.point(
                        [
                            at[0] - s * side * w + c * w * 0.72,
                            at[1] + w * 0.13,
                            at[2] + c * side * w + s * w * 0.72,
                        ],
                        col.map(|v| v * 1.2),
                        phase,
                        at[1] - y,
                    );
                }
                self.indices.extend([i, i + 1, i + 2, i, i + 3, i + 1]);
            }
        }
    }

    pub fn grow(plants: &[Plant]) -> Self {
        let mut mesh = Self {
            positions: Vec::with_capacity(plants.len() * 44 * 3),
            colors: Vec::with_capacity(plants.len() * 44 * 3),
            wind: Vec::with_capacity(plants.len() * 44 * 2),
            indices: Vec::with_capacity(plants.len() * 30 * 3),
        };
        for plant in plants {
            let [x, _, z] = plant.position;
            let phase = std::f32::consts::TAU * (3. * x + 2. * z) / ROOM_SIZE;
            let angle = grid::unit(plant.variant) * std::f32::consts::TAU;
            let (count, spread, height, width) = match plant.habit {
                Habit::Fern => {
                    mesh.fern(plant, phase, angle);
                    continue;
                }
                Habit::Rosette => (9, 1.16, 0.82, 0.20),
                Habit::Tussock => (12, 1.08, 1.07, 0.095),
                Habit::Wildflower => (5, 0.63, 0.62, 0.10),
                Habit::SeedGrass => (7, 0.64, 0.84, 0.070),
                Habit::Reed => (8, 0.45, 1.10, 0.067),
            };
            for j in 0..count {
                let scale = plant.height * (0.72 + 0.38 * grid::unit(variation(plant.variant ^ j)));
                let outer = j as f32 / count as f32;
                let shape = [
                    scale * spread * (0.22 + outer),
                    scale * height * (1. - 0.68 * outer),
                    scale * width,
                ];
                mesh.leaf(
                    plant.position,
                    angle + 2.4 * j as f32,
                    shape,
                    plant.leaf.map(|v| {
                        v * (0.85 + 0.3 * grid::unit(variation(plant.variant ^ (j + 100))))
                    }),
                    phase,
                );
            }
            match plant.habit {
                Habit::Wildflower => {
                    mesh.bloom(plant, phase, angle, 1.0);
                    mesh.bloom(plant, phase, angle + 2.4, 0.75);
                }
                Habit::SeedGrass | Habit::Reed => {
                    mesh.seedhead(plant, phase, angle, 1.0);
                }
                _ => {}
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    #[test]
    fn adjacent_tiles_have_identical_ground_at_shared_edges() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -1,
            y: -2,
        };
        let east = PitRoomContext { x: 0, ..ctx };
        let north = PitRoomContext { y: -1, ..ctx };
        let origin = pit_room(&ctx);
        let right = pit_room(&east);
        let above = pit_room(&north);
        for j in 0..=80 {
            let v = j as f32 * 0.5 - HALF;
            assert_eq!(
                ground_colors(&ctx, &origin, &[HALF, 0., v]),
                ground_colors(&east, &right, &[-HALF, 0., v])
            );
            assert_eq!(
                ground_colors(&ctx, &origin, &[v, 0., HALF]),
                ground_colors(&north, &above, &[v, 0., -HALF])
            );
        }
    }

    #[test]
    fn cover_is_bounded_and_rooted_across_the_four_reference_rooms() {
        let mut triangles = 0;
        for (x, y) in [(3, 4), (-3, -1), (0, 0), (-1, -2)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let stand = plants(&ctx, &layout, &ground);
            assert!(!stand.is_empty() && stand.len() <= 54 * 54);
            assert_eq!(stand, plants(&ctx, &layout, &ground));
            assert!(stand.iter().any(|p| p.habit == Habit::Wildflower));
            assert!(stand.iter().filter(|p| p.habit == Habit::Reed).all(|p| {
                let [x, h, z] = p.position;
                let depth = water_depth(&ctx, x, z) - 0.45 * h.max(0.);
                (-0.045..=0.).contains(&depth)
            }));
            for p in &stand {
                let [x, h, z] = p.position;
                assert_eq!(surface(&ground, x, z), Some(h));
                assert!(!reserved(&layout, x, z));
                assert!(water_depth(&ctx, x, z) - 0.45 * h.max(0.) <= 0.);
            }
            let cover = Cover::grow(&stand);
            assert_eq!(cover.positions.len(), cover.colors.len());
            assert_eq!(cover.positions.len() / 3, cover.wind.len() / 2);
            triangles += cover.indices.len() / 3;
            assert!(cover.indices.len() <= 48_000 * 3);
            assert!(cover.positions.iter().all(|v| v.is_finite()));
            assert!(cover.colors.iter().all(|v| v.is_finite()));
            assert!(cover.wind.as_chunks::<2>().0.iter().any(|w| w[1] > 0.65));
            assert!(cover
                .indices
                .iter()
                .all(|i| (*i as usize) < cover.positions.len() / 3));
        }
        assert!(triangles / 4 <= 30_000);
    }
}
