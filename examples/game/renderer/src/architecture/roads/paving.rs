//! Hand-set paving within the surveyed road mask.
use super::*;

const MORTAR: f32 = 0.011;
const FOOT: f32 = 0.008;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Finish {
    class: u8,
    inlay: bool,
}

impl Finish {
    fn at(road: &RoadNetwork, tile: usize) -> Self {
        let class = road.tiles[tile];
        Self {
            class,
            inlay: class == 3 && (1.0..1.48).contains(&distance(tile_center(tile), road.plaza)),
        }
    }

    fn stone(self, palette: &Palette) -> Color {
        let stone = blend(palette.rock, palette.stone, 0.56);
        let value = stone[0] * 0.21 + stone[1] * 0.72 + stone[2] * 0.07;
        let mineral = blend(stone, [value; 3], 0.42);
        match self.class {
            _ if self.inlay => blend(mineral, DEEP_TEAL, 0.52),
            1 => blend(mineral, palette.rock, 0.21),
            4 => blend(mineral, [0.68, 0.58, 0.48], 0.28),
            _ => mineral,
        }
    }

    fn surface(self) -> Surface {
        if self.inlay {
            Surface::PavingInlay
        } else {
            Surface::Paving
        }
    }
}

fn at(ground: &RoomTerrain, [x, z]: [f32; 2], relief: f32) -> Point {
    [x, height(ground, x, z) + relief, z]
}

fn corner_heights(ground: &RoomTerrain, [x, z]: [f32; 2]) -> [f32; 4] {
    let r = TILE * 0.5;
    [
        height(ground, x - r, z - r),
        height(ground, x + r, z - r),
        height(ground, x + r, z + r),
        height(ground, x - r, z + r),
    ]
}

fn same_bed_plane([a, b, c, d]: [f32; 4], next: [f32; 4]) -> bool {
    let cross_slope = d - a;
    let planar = [
        c - b - cross_slope,
        next[1] - 2. * b + a,
        next[2] - 2. * b + a - cross_slope,
    ];
    // The whole bed and the triangulated cap lie within these residuals
    // from the reference plane, keeping the crown above intervening ridges.
    planar.into_iter().fold(0_f32, f32::max) - planar.into_iter().fold(0_f32, f32::min) < 0.046
}

fn mortar(mesh: &mut Architecture, [x, z]: [f32; 2], heights: [f32; 4], color: Color) {
    let r = TILE * 0.5;
    let [a, b, c, d] = heights.map(|h| h + MORTAR);
    // This bed follows the terrain's diagonal exactly. The top of the
    // bevel conceals it except in the joints and along the exposed edges.
    mesh.face_as(
        &[
            [x - r, a, z - r],
            [x - r, d, z + r],
            [x + r, c, z + r],
            [x + r, b, z - r],
        ],
        color,
        Surface::Paving,
    );
}

pub(super) fn emit(
    road: &RoadNetwork,
    mesh: &mut Architecture,
    ground: &RoomTerrain,
    palette: &Palette,
    seed: u32,
) {
    let bedding = tint(blend(palette.rock, [0.44, 0.42, 0.40], 0.32), 0.60);
    let mut tile = 0;
    while tile < road.tiles.len() {
        let finish = Finish::at(road, tile);
        if finish.class == 0 {
            tile += 1;
            continue;
        }
        let center = tile_center(tile);
        let first = corner_heights(ground, center);
        let row = tile / TILES;
        let col = tile % TILES;
        let key = grid::hash32(seed ^ (tile as u32).wrapping_mul(0x9e37_79b9));
        let mut rng = Random::new(key);
        let mut span = 1;
        mortar(mesh, center, first, bedding);

        // Break the cross joints between courses. Long stones can bridge
        // two accepted cells of the same finish over a nearly planar bed.
        if col + 1 < TILES
            && (col + row).is_multiple_of(2)
            && Finish::at(road, tile + 1) == finish
            && rng.range(0., 1.) > if finish.class == 1 { 0.26 } else { 0.05 }
        {
            let next = [center[0] + TILE, center[1]];
            let second = corner_heights(ground, next);
            if same_bed_plane(first, second) {
                mortar(mesh, next, second, bedding);
                span = 2;
            }
        }
        let edge = [-1., 1.].into_iter().any(|offset| {
            !road.covers([center[0], center[1] + offset * TILE])
                || !road.covers([center[0] + offset * TILE, center[1]])
        });
        let tone = rng.range(0.89, 1.09) * if edge { 0.96 } else { 1.02 };
        let variation = (grid::unit(grid::hash32(key ^ 0x20d1_ed95)) - 0.5) * 0.12;
        let stone_color = finish.stone(palette);
        let color = tint(
            [
                stone_color[0] * (1. + variation),
                stone_color[1],
                stone_color[2] * (1. - variation),
            ],
            tone,
        );
        let stone = Stone {
            center: [center[0] + (span - 1) as f32 * TILE * 0.5, center[1]],
            span,
            color,
            surface: finish.surface(),
            folded_bed: span == 1 && (first[0] - first[1] + first[2] - first[3]).abs() > 0.049,
        };
        stone.emit(mesh, ground, &mut rng);
        tile += span;
    }
}

struct Stone {
    center: [f32; 2],
    span: usize,
    color: Color,
    surface: Surface,
    folded_bed: bool,
}

// Four corners, an optional hewn corner and two points at a terrain fold.
const MAX_VERTICES: usize = 7;

impl Stone {
    fn emit(&self, mesh: &mut Architecture, ground: &RoomTerrain, rng: &mut Random) {
        let gap = rng.range(0.014, 0.026);
        let half = [self.span as f32 * TILE * 0.5 - gap, TILE * 0.5 - gap];
        let skew = [rng.range(-0.024, 0.024), rng.range(-0.042, 0.042)];
        let depth = rng.range(0.060, 0.084);
        let shoulder = rng.range(0.026, 0.040);
        let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
        let chamfer = rng.range(0., 0.37);
        let chip = (rng.range(0., 4.) as usize).min(3);
        let mut outline = [[0.; 2]; MAX_VERTICES];
        let mut count = 0;
        for (i, corner) in corners.into_iter().enumerate() {
            if i == chip && chamfer > 0.15 {
                let before = corners[(i + 3) % 4];
                let after = corners[(i + 1) % 4];
                for adjacent in [before, after] {
                    outline[count] = std::array::from_fn(|k| {
                        corner[k] + (adjacent[k] - corner[k]) * chamfer * 0.5
                    });
                    count += 1;
                }
            } else {
                outline[count] = corner;
                count += 1;
            }
        }
        let skewed = |[u, v]: [f32; 2]| [u + skew[0] * v, v + skew[1] * u];
        let to_world = |point: [f32; 2], widths: [f32; 2]| {
            std::array::from_fn(|k| self.center[k] + point[k] * widths[k])
        };
        let profile = |point, width, relief| at(ground, to_world(point, width), relief);
        let crown = half.map(|w| w - shoulder);
        let inclination = [rng.range(-0.004, 0.004), rng.range(-0.004, 0.004)];
        let mut base = [[0.; 3]; MAX_VERTICES];
        let mut top = [[0.; 3]; MAX_VERTICES];
        let mut cuts = [0; 2];
        let mut n_cuts = 0;
        let mut n = 0;
        let mut push = |p: [f32; 2]| {
            let index = n;
            base[index] = profile(p, half, FOOT);
            let worn_height = depth + p[0] * inclination[0] + p[1] * inclination[1];
            top[index] = profile(p, crown, worn_height);
            n += 1;
            index
        };
        for i in 0..count {
            let a = skewed(outline[i]);
            let b = skewed(outline[(i + 1) % count]);
            let index = push(a);
            if self.folded_bed {
                let side_a = a[0] - a[1];
                let side_b = b[0] - b[1];
                // Both rings shrink around the terrain diagonal, so the
                // same cut keeps the cap and shoulder joined on a fold.
                if side_a.abs() < 1e-6 {
                    cuts[n_cuts] = index;
                    n_cuts += 1;
                } else if side_b.abs() >= 1e-6 && side_a.signum() != side_b.signum() {
                    let t = side_a / (side_a - side_b);
                    cuts[n_cuts] = push(std::array::from_fn(|k| a[k] + t * (b[k] - a[k])));
                    n_cuts += 1;
                }
            }
        }

        for i in 0..n {
            let j = (i + 1) % n;
            let shoulder_color = tint(self.color, rng.range(0.80, 0.99));
            let contact = tint(self.color, 0.48);
            let first = mesh.colors.len();
            mesh.face_as(
                &[base[i], top[i], top[j], base[j]],
                shoulder_color,
                self.surface,
            );
            mesh.colors[first..first + 3].copy_from_slice(&contact);
            mesh.colors[first + 9..first + 12].copy_from_slice(&contact);
        }
        if n_cuts == 2 {
            let [a, b] = cuts;
            mesh.top_as(&top[a..=b], self.color, self.surface);
            let mut other = [[0.; 3]; MAX_VERTICES];
            let tail = n - b;
            other[..tail].copy_from_slice(&top[b..n]);
            other[tail..tail + a + 1].copy_from_slice(&top[..=a]);
            mesh.top_as(&other[..tail + a + 1], self.color, self.surface);
        } else {
            mesh.top_as(&top[..n], self.color, self.surface);
        }
    }
}
