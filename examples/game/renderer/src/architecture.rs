//! Seeded, room-local sun temple remains. The stonework stays inside the
//! collision footprints and trees spread their branches above head height.
use crate::wall_layout::{wall_pieces, WallPiece};
use game_sim::{
    grid,
    mobpit::{
        PitRoomContext, PitRoomLayout, Platform, Ramp, RoomTerrain, OBSTACLE_HEIGHT, WALL_HEIGHT,
    },
};
use std::f32::consts::TAU;

type Point = [f32; 3];
type Color = [f32; 3];

const GOLD: Color = [0.93, 0.58, 0.19];
const BRONZE: Color = [0.38, 0.23, 0.075];
const TEAL: Color = [0.13, 0.68, 0.58];
const DEEP_TEAL: Color = [0.07, 0.29, 0.26];
const BARK: Color = [0.42, 0.25, 0.14];

fn tint(color: Color, amount: f32) -> Color {
    color.map(|v| (v * amount).min(1.))
}

fn blend(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t)
}

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn scaled(a: Point, s: f32) -> Point {
    a.map(|v| v * s)
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: Point) -> Point {
    scaled(a, 1. / a.iter().map(|v| v * v).sum::<f32>().sqrt())
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = grid::hash32(self.0.wrapping_add(0x9e37_79b9));
        grid::unit(self.0)
    }

    fn range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next() * (max - min)
    }
}

struct Palette {
    stone: Color,
    rock: Color,
    leaves: Color,
    moss: Color,
}

impl Palette {
    fn for_biome(biome: u8) -> Self {
        let (stone, rock, leaves, moss) = match biome {
            0 => (
                [0.67, 0.70, 0.67],
                [0.43, 0.47, 0.47],
                [0.33, 0.69, 0.43],
                [0.45, 0.61, 0.25],
            ),
            1 => (
                [0.86, 0.70, 0.47],
                [0.64, 0.50, 0.36],
                [0.49, 0.72, 0.26],
                [0.55, 0.63, 0.24],
            ),
            2 => (
                [0.70, 0.68, 0.48],
                [0.46, 0.49, 0.40],
                [0.29, 0.76, 0.36],
                [0.37, 0.65, 0.20],
            ),
            _ => (
                [0.83, 0.72, 0.54],
                [0.54, 0.53, 0.43],
                [0.39, 0.82, 0.29],
                [0.48, 0.75, 0.22],
            ),
        };
        Self {
            stone,
            rock,
            leaves,
            moss,
        }
    }
}

#[derive(Default)]
pub(crate) struct Architecture {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub hearths: Vec<Point>,
}

impl Architecture {
    // Isolate each face to retain the chiseled edges under per-vertex lighting.
    fn face(&mut self, points: &[Point], color: Color) {
        let start = (self.positions.len() / 3) as u32;
        for &point in points {
            self.positions.extend(point);
            self.colors.extend(color);
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend([start, start + i, start + i + 1]);
        }
    }

    // Ring points increase clockwise when viewed from above (+x toward +z).
    // Side faces are wound outward. Adjacent ring radii make bevels and trim.
    fn join(&mut self, lower: &[Point], upper: &[Point], color: Color) {
        for i in 0..lower.len() {
            let j = (i + 1) % lower.len();
            self.face(&[lower[i], upper[i], upper[j], lower[j]], color);
        }
    }

    fn top(&mut self, ring: &[Point], color: Color) {
        let points: Vec<_> = ring.iter().rev().copied().collect();
        self.face(&points, color);
    }

    // Axially symmetric masonry, including fluted shafts with alternating radii.
    fn lathe(
        &mut self,
        origin: Point,
        profile: &[(f32, f32, Color)],
        sides: usize,
        angle: f32,
        flute: f32,
    ) {
        let mut lower = Vec::new();
        for &(height, radius, color) in profile {
            let upper: Vec<_> = (0..sides)
                .map(|i| {
                    let (s, c) = (angle + TAU * i as f32 / sides as f32).sin_cos();
                    let r = radius * if i % 2 == 0 { 1. } else { 1. - flute };
                    add(origin, [r * c, height, r * s])
                })
                .collect();
            if !lower.is_empty() {
                self.join(&lower, &upper, color);
            }
            lower = upper;
        }
        self.top(&lower, tint(profile.last().unwrap().2, 1.13));
    }

    // A tapered limb, straight between two branch joints. It is oriented
    // independently of the trunk axis to expose the angled bark facets.
    fn limb(&mut self, a: Point, b: Point, radii: [f32; 2], color: Color, sides: usize) {
        let direction = unit(add(b, scaled(a, -1.)));
        let reference = if direction[1].abs() > 0.9 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let u = unit(cross(direction, reference));
        let v = cross(u, direction);
        let ring = |origin, radius| {
            (0..sides)
                .map(|i| {
                    let (s, c) = (TAU * i as f32 / sides as f32).sin_cos();
                    add(origin, scaled(add(scaled(u, c), scaled(v, s)), radius))
                })
                .collect::<Vec<_>>()
        };
        let lower = ring(a, radii[0]);
        let upper = ring(b, radii[1]);
        for i in 0..sides {
            let j = (i + 1) % sides;
            let tone = tint(color, 0.80 + 0.29 * (i % 3) as f32 / 2.);
            self.face(&[lower[i], upper[i], upper[j], lower[j]], tone);
        }
        self.top(&upper, tint(color, 1.16));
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
        // Recessed shadowed bed joints, foot course and continuous cornice.
        self.block(
            mesh,
            [0., -0.04, 0.],
            [len, 0.22, d],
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
        self.block(mesh, [0., 1.145, 0.], [len, 0.041, d - 0.02], BRONZE, 0.006);
        self.block(
            mesh,
            [0., 1.186, 0.],
            [len - 0.008, 0.15, d - 0.031],
            DEEP_TEAL,
            0.008,
        );
        self.block(mesh, [0., 1.336, 0.], [len, 0.042, d - 0.015], GOLD, 0.005);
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
                mesh.face(&diamond.map(|p| self.point(p)), face);
                let chevron = [
                    [x + 0.19, 1.216, z],
                    [x + 0.27, 1.261, z],
                    [x + 0.19, 1.305, z],
                    [x + 0.23, 1.261, z],
                ];
                mesh.face(&chevron.map(|p| self.point(p)), tint(GOLD, 0.76));
            }
        }
        for _ in 0..(len / 3.5).ceil() as usize {
            let x = rng.range(-len * 0.45, len * 0.45);
            // A spread of moss on the cap, trailing small leaves over the edge.
            let span = rng.range(0.27, 0.68).min(len * 0.25);
            for _ in 0..5 {
                let a = (x + rng.range(-span, span)).clamp(-len * 0.5 + 0.04, len * 0.5 - 0.26);
                let b = a + rng.range(0.09, 0.18);
                mesh.face(
                    &[
                        [a, WALL_HEIGHT + 0.002, -d * 0.22],
                        [a + 0.07, WALL_HEIGHT + 0.003, d * 0.15],
                        [b, WALL_HEIGHT + 0.002, d * 0.24],
                        [b + 0.04, WALL_HEIGHT + 0.002, -d * 0.12],
                    ]
                    .map(|p| self.point(p)),
                    tint(palette.moss, rng.range(0.72, 1.12)),
                );
            }
            for side in [-1., 1.] {
                let z = side * (d * 0.5 - 0.002);
                let steps = 3 + (rng.next() * 5.) as usize;
                for j in 0..steps {
                    let y = 1.48 - j as f32 * 0.14;
                    let x = x + (j as f32 * 1.6).sin() * 0.10;
                    let color = tint(palette.moss, rng.range(0.72, 1.18));
                    for sign in [-1., 1.] {
                        mesh.face(
                            &[
                                [x, y + 0.05, z],
                                [x + sign * 0.14, y + 0.015, z],
                                [x + sign * 0.15, y - 0.12, z],
                                [x + sign * 0.045, y - 0.07, z],
                            ]
                            .map(|p| self.point(p)),
                            color,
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
            [0., -0.04, 0.],
            [d, 0.30, d],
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
        self.block(mesh, [0., 1.28, 0.], [d, 0.07, d], GOLD, 0.01);
        self.block(mesh, [0., 1.35, 0.], [d - 0.01, 0.13, d - 0.01], TEAL, 0.01);
        self.block(mesh, [0., 1.48, 0.], [d, 0.12, d], stone, 0.02);
    }
}

fn column(mesh: &mut Architecture, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let stone = tint(palette.stone, rng.range(0.84, 1.09));
    let angle = rng.range(0., TAU);
    let shadow = tint(stone, 0.55);
    let pedestal = [
        (-0.04, r * 0.98, stone),
        (0.14, r * 0.98, stone),
        (0.21, r * 0.88, tint(stone, 1.15)),
        (0.39, r * 0.88, stone),
        (0.44, r * 0.91, shadow),
        (0.50, r * 0.91, GOLD),
        (0.57, r * 0.67, stone),
    ];
    mesh.lathe(origin, &pedestal, 12, angle, 0.);
    mesh.lathe(
        origin,
        &[
            (0.55, r * 0.65, stone),
            (0.74, r * 0.65, stone),
            (1.91, r * 0.55, tint(stone, 1.03)),
            (2.00, r * 0.58, stone),
        ],
        20,
        angle,
        0.15,
    );
    mesh.lathe(
        origin,
        &[
            (1.93, r * 0.60, stone),
            (1.99, r * 0.69, stone),
            (2.04, r * 0.69, BRONZE),
            (2.15, r * 0.73, TEAL),
            (2.19, r * 0.75, GOLD),
            (2.30, r * 0.96, stone),
            (2.36, r * 0.96, stone),
            (OBSTACLE_HEIGHT, r * 0.86, tint(stone, 1.07)),
        ],
        12,
        angle,
        0.,
    );
    // Bright inset cartouches on the lower pedestal, and small creeping vines.
    for k in 0..6 {
        let a = angle + TAU / 24. + k as f32 * TAU / 6.;
        let (s, c) = a.sin_cos();
        let at = |u: f32, y: f32| add(origin, [r * 0.86 * c - u * s, y, r * 0.86 * s + u * c]);
        mesh.face(
            &[
                at(-r * 0.10, 0.30),
                at(0., 0.23),
                at(r * 0.10, 0.30),
                at(0., 0.39),
            ],
            TEAL,
        );
    }
    for _ in 0..2 {
        let a = rng.range(0., TAU);
        for j in 0..8 {
            let a = a + j as f32 * 0.19;
            let (s, c) = a.sin_cos();
            let y = 0.57 + j as f32 * 0.135;
            let radius = r * (0.65 - (y - 0.74).max(0.) * 0.085);
            let root = add(origin, [radius * c, y, radius * s]);
            let tip = add(root, [-s * 0.16, -0.12, c * 0.16]);
            mesh.face(
                &[
                    root,
                    add(root, [c * 0.025, -0.11, s * 0.025]),
                    tip,
                    add(tip, [-c * 0.025, 0.055, -s * 0.025]),
                ],
                tint(palette.moss, rng.range(0.75, 1.15)),
            );
        }
    }
}

fn altar(mesh: &mut Architecture, origin: Point, r: f32, palette: &Palette) {
    let stone = palette.stone;
    mesh.lathe(
        origin,
        &[
            (-0.04, r * 0.99, stone),
            (0.16, r * 0.99, stone),
            (0.25, r * 0.85, stone),
            (0.40, r * 0.85, tint(stone, 0.83)),
            (0.46, r * 0.82, GOLD),
            (0.57, r * 0.68, stone),
            (1.58, r * 0.53, stone),
            (1.65, r * 0.59, stone),
            (1.72, r * 0.63, DEEP_TEAL),
            (1.81, r * 0.64, TEAL),
            (1.86, r * 0.68, GOLD),
            (1.91, r * 0.55, BRONZE),
        ],
        12,
        TAU / 24.,
        0.,
    );
    // A hollow hammered bowl. The reversed inward slope leads to a dark bed
    // of coals, where the renderer places the animated flames.
    mesh.lathe(
        origin,
        &[
            (1.88, r * 0.46, BRONZE),
            (2.03, r * 0.53, BRONZE),
            (2.22, r * 0.76, tint(GOLD, 0.78)),
            (2.28, r * 0.83, GOLD),
            (2.36, r * 0.83, GOLD),
            (2.36, r * 0.70, tint(GOLD, 1.12)),
            (2.18, r * 0.49, BRONZE),
            (2.09, r * 0.29, [0.19, 0.09, 0.035]),
        ],
        12,
        0.,
        0.,
    );
    mesh.hearths.push(add(origin, [0., 2.10, 0.]));
    for j in 0..8 {
        let (s, c) = (TAU * j as f32 / 8.).sin_cos();
        let at = |u: f32, y: f32, relief: f32| {
            let radius = r * (0.68 - (y - 0.57) * 0.15 / 1.01 + relief);
            add(origin, [radius * c - u * s, y, radius * s + u * c])
        };
        mesh.face(
            &[
                at(0., 0.79, 0.002),
                at(r * 0.10, 1.06, 0.002),
                at(0., 1.35, 0.002),
                at(-r * 0.10, 1.06, 0.002),
            ],
            DEEP_TEAL,
        );
        mesh.face(
            &[
                at(0., 0.94, 0.011),
                at(r * 0.054, 1.06, 0.011),
                at(0., 1.20, 0.011),
                at(-r * 0.054, 1.06, 0.011),
            ],
            GOLD,
        );
    }
}

/// An irregular polyhedral volume, with tapered rings and independently
/// coloured triangles. Used for both crags and clumps of foliage.
fn crag(
    mesh: &mut Architecture,
    center: Point,
    scale: Point,
    color: Color,
    top_color: Color,
    rng: &mut Random,
    sides: usize,
) {
    let angle = rng.range(0., TAU);
    let mut rings = Vec::new();
    for (height, radius, shift) in [
        (-0.86, 0.65, 0.),
        (-0.27, 1., 0.10),
        (0.38, 0.85, 0.13),
        (0.83, 0.43, 0.13),
    ] {
        let ring: Vec<_> = (0..sides)
            .map(|i| {
                let (s, c) =
                    (angle + TAU * i as f32 / sides as f32 + shift + rng.range(-0.08, 0.08))
                        .sin_cos();
                let r = radius * rng.range(0.83, 1.12);
                add(
                    center,
                    [
                        scale[0] * c * r,
                        scale[1] * (height + rng.range(-0.12, 0.12)),
                        scale[2] * s * r,
                    ],
                )
            })
            .collect();
        rings.push(ring);
    }
    let peak = add(
        center,
        [
            scale[0] * rng.range(-0.19, 0.19),
            scale[1],
            scale[2] * rng.range(-0.19, 0.19),
        ],
    );
    for (layer, pair) in rings.windows(2).enumerate() {
        for i in 0..sides {
            let j = (i + 1) % sides;
            let color = blend(color, top_color, layer as f32 * 0.34);
            mesh.face(
                &[pair[0][i], pair[1][i], pair[1][j]],
                tint(color, rng.range(0.78, 1.14)),
            );
            mesh.face(
                &[pair[0][i], pair[1][j], pair[0][j]],
                tint(color, rng.range(0.78, 1.14)),
            );
        }
    }
    let ring = rings.last().unwrap();
    for i in 0..sides {
        mesh.face(
            &[ring[i], peak, ring[(i + 1) % sides]],
            tint(top_color, rng.range(0.87, 1.13)),
        );
    }
    mesh.face(&rings[0], tint(color, 0.65));
}

fn rock(mesh: &mut Architecture, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let angle = rng.range(0., TAU);
    let high = (1.10 + r * 0.48).min(OBSTACLE_HEIGHT);
    let stone = tint(palette.rock, rng.range(0.88, 1.18));
    let moss = blend(stone, palette.moss, rng.range(0.18, 0.68));
    crag(
        mesh,
        add(origin, [0., high * 0.50, 0.]),
        [r * 0.82, high * 0.54, r * 0.82],
        stone,
        moss,
        rng,
        7,
    );
    for i in 0..3 {
        let (s, c) = (angle + TAU * i as f32 / 3.).sin_cos();
        let size = rng.range(0.36, 0.46) * r;
        let height = high * rng.range(0.26, 0.50);
        crag(
            mesh,
            add(origin, [r * 0.53 * c, height * 0.5, r * 0.53 * s]),
            [size, height * 0.57, size * 0.95],
            tint(stone, 0.85),
            moss,
            rng,
            5,
        );
    }
}

fn tree(mesh: &mut Architecture, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let height = rng.range(4.1, 5.9) + r * 0.38;
    let lean = rng.range(0., TAU);
    let (s, c) = lean.sin_cos();
    let lower = add(origin, [c * 0.15, height * 0.32, s * 0.15]);
    let fork = add(origin, [c * 0.44, height * 0.61, s * 0.44]);
    let trunk = tint(BARK, rng.range(0.87, 1.21));
    mesh.limb(
        add(origin, [0., -0.06, 0.]),
        lower,
        [r * 0.72, r * 0.43],
        trunk,
        8,
    );
    mesh.limb(lower, fork, [r * 0.43, r * 0.28], trunk, 7);
    for i in 0..5 {
        let a = lean + TAU * i as f32 / 5. + rng.range(-0.2, 0.2);
        let (s, c) = a.sin_cos();
        let tip = add(origin, [c * r * 0.91, 0.015, s * r * 0.91]);
        mesh.limb(
            add(origin, [c * r * 0.23, 0.51, s * r * 0.23]),
            tip,
            [r * 0.30, r * 0.07],
            trunk,
            5,
        );
    }
    let leaf = tint(palette.leaves, rng.range(0.81, 1.10));
    let spread = rng.range(1.40, 1.93) + r * 0.24;
    let branches = 4 + (rng.next() * 2.) as usize;
    for i in 0..branches {
        let a = lean + TAU * i as f32 / branches as f32 + rng.range(-0.24, 0.24);
        let (s, c) = a.sin_cos();
        let reach = spread * rng.range(0.62, 0.93);
        let tip = add(
            origin,
            [c * reach, height * rng.range(0.73, 0.89), s * reach],
        );
        let elbow = add(fork, [c * reach * 0.55, height * 0.05, s * reach * 0.55]);
        mesh.limb(
            if i % 2 == 0 { lower } else { fork },
            elbow,
            [r * 0.27, r * 0.16],
            trunk,
            5,
        );
        mesh.limb(elbow, tip, [r * 0.16, r * 0.045], trunk, 5);
        let tone = tint(leaf, rng.range(0.73, 1.05));
        let size = spread * rng.range(0.65, 0.88);
        crag(
            mesh,
            tip,
            [size, spread * rng.range(0.50, 0.69), size * 0.87],
            tint(tone, 0.52),
            tint(tone, 1.11),
            rng,
            7,
        );
    }
    let top = add(origin, [c * 0.38, height * 0.98, s * 0.38]);
    mesh.limb(fork, top, [r * 0.29, r * 0.06], trunk, 6);
    crag(
        mesh,
        top,
        [spread * 0.79, spread * 0.67, spread * 0.69],
        tint(leaf, 0.62),
        tint(leaf, 1.18),
        rng,
        8,
    );
}

fn crystal(mesh: &mut Architecture, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    mesh.lathe(
        origin,
        &[
            (-0.04, r * 0.98, palette.stone),
            (0.15, r * 0.98, palette.stone),
            (0.26, r * 0.85, GOLD),
            (0.43, r * 0.79, palette.stone),
        ],
        10,
        0.,
        0.,
    );
    let glint = [0.31, 0.89, 0.86];
    let angle = rng.range(0., TAU);
    for i in 0..5 {
        let (s, c) = (angle + TAU * i as f32 / 5.).sin_cos();
        let main = i == 0;
        let pos = if main {
            origin
        } else {
            add(origin, [r * 0.53 * c, 0., r * 0.53 * s])
        };
        let h = if main { 2.4 } else { rng.range(1.18, 1.81) };
        let width = r * if main { 0.44 } else { 0.24 };
        let lower = add(pos, [0., 0.39, 0.]);
        let upper = add(pos, [c * r * 0.12, h - width * 0.62, s * r * 0.12]);
        mesh.limb(lower, upper, [width * 0.81, width], TEAL, 6);
        let tip = add(upper, [c * r * 0.10, width * 0.62, s * r * 0.10]);
        mesh.limb(upper, tip, [width, 0.018], glint, 6);
    }
}

fn height(terrain: &RoomTerrain, x: f32, z: f32) -> f32 {
    let u = (x - terrain.min_x) / terrain.cell;
    let v = (z - terrain.min_y) / terrain.cell;
    let w = usize::from(terrain.nx);
    let i = v.floor() as usize * w + u.floor() as usize;
    let [a, b, c, d] = [i, i + 1, i + w, i + w + 1].map(|j| terrain.heights[j]);
    if [a, b, c, d].iter().any(|h| *h < -100.) {
        return 0.;
    }
    let (u, v) = (u.fract(), v.fract());
    if u > v {
        a + (b - a) * u + (d - b) * v
    } else {
        a + (c - a) * v + (d - c) * u
    }
}

/// A masonry deck in a frame whose length follows the direction of ascent.
/// Its paved surface is tessellated on the exact collision plane, so the
/// decorative bands also work on steep, impassable faces.
struct Deck {
    origin: [f32; 2],
    length: f32,
    width: f32,
    direction: u8,
    bottom: f32,
    low: f32,
    high: f32,
}

impl Deck {
    fn ramp(ramp: &Ramp) -> Self {
        let (dx, dz) = (ramp.x1 - ramp.x0, ramp.y1 - ramp.y0);
        let (origin, length, width) = match ramp.uphill {
            0 => ([ramp.x0, ramp.y0], dx, dz),
            1 => ([ramp.x1, ramp.y1], dx, dz),
            2 => ([ramp.x1, ramp.y0], dz, dx),
            _ => ([ramp.x0, ramp.y1], dz, dx),
        };
        Self {
            origin,
            length,
            width,
            direction: ramp.uphill,
            bottom: 0.,
            low: 0.,
            high: ramp.height,
        }
    }

    fn platform(platform: &Platform) -> Self {
        Self {
            origin: [platform.x0, platform.y0],
            length: platform.x1 - platform.x0,
            width: platform.y1 - platform.y0,
            direction: 0,
            bottom: if platform.height > 0. { 0. } else { -4. },
            low: platform.height,
            high: platform.height,
        }
    }

    fn top(&self, u: f32) -> f32 {
        self.low + (self.high - self.low) * u / self.length
    }

    fn point(&self, u: f32, v: f32, y: f32) -> Point {
        let [x, z] = self.origin;
        match self.direction {
            0 => [x + u, y, z + v],
            1 => [x - u, y, z - v],
            2 => [x - v, y, z + u],
            _ => [x + v, y, z - u],
        }
    }

    fn paving_axis(size: f32) -> Vec<(f32, f32, u8)> {
        let border = (size * 0.11).min(0.18);
        let inner = size - 2. * border;
        let count = (inner / 0.85).ceil() as usize;
        let mut strips = vec![(0., border * 0.66, 2), (border * 0.66, border, 3)];
        let span = inner / count as f32;
        for i in 0..count {
            let a = border + span * i as f32;
            let b = border + span * (i + 1) as f32;
            let gap = if i + 1 == count { 0. } else { 0.018 };
            strips.push((a, b - gap, 0));
            if gap > 0. {
                strips.push((b - gap, b, 1));
            }
        }
        strips.extend([
            (size - border, size - border * 0.66, 3),
            (size - border * 0.66, size, 2),
        ]);
        strips
    }

    fn pave(&self, mesh: &mut Architecture, stone: Color, rng: &mut Random) {
        let across = Self::paving_axis(self.width);
        for (u0, u1, a) in Self::paving_axis(self.length) {
            for &(v0, v1, b) in &across {
                let surface = match a.max(b) {
                    3 => DEEP_TEAL,
                    2 => tint(stone, 1.13),
                    1 => tint(stone, 0.62),
                    _ => tint(stone, rng.range(0.85, 1.11)),
                };
                let top = |u, v| self.point(u, v, self.top(u));
                let points = [top(u0, v0), top(u0, v1), top(u1, v1), top(u1, v0)];
                mesh.face(&points, surface);
            }
        }
        let corners = [
            [0., 0.],
            [self.length, 0.],
            [self.length, self.width],
            [0., self.width],
        ];
        // Each side has a shadowed skirt, masonry courses and a contrasting
        // cornice. Courses taper to the ramp's low edge as its height vanishes.
        for i in 0..4 {
            let [u0, v0] = corners[i];
            let [u1, v1] = corners[(i + 1) % 4];
            let span = (u1 - u0).hypot(v1 - v0);
            let count = (span / 1.1).ceil() as usize;
            let course_count = ((self.high - self.bottom) / 0.4).ceil().max(1.) as usize;
            for row in 0..course_count {
                let a = 0.87 * row as f32 / course_count as f32;
                let b = 0.87 * (row + 1) as f32 / course_count as f32;
                for column in 0..count {
                    let t0 = column as f32 / count as f32;
                    let t1 = (column + 1) as f32 / count as f32;
                    let stone_color = tint(stone, rng.range(0.60, 0.91));
                    let face = |mesh: &mut Architecture,
                                t0: f32,
                                t1: f32,
                                a: f32,
                                b: f32,
                                color: Color| {
                        let at = |t: f32, f: f32| {
                            let (u, v) = (u0 + (u1 - u0) * t, v0 + (v1 - v0) * t);
                            self.point(u, v, self.bottom + (self.top(u) - self.bottom) * f)
                        };
                        let points = [at(t0, a), at(t0, b), at(t1, b), at(t1, a)];
                        if points[0] == points[1] && points[2] == points[3] {
                            return;
                        }
                        if points[0] == points[1] {
                            mesh.face(&[points[0], points[2], points[3]], color);
                        } else if points[2] == points[3] {
                            mesh.face(&points[..3], color);
                        } else {
                            mesh.face(&points, color);
                        }
                    };
                    let seam = (0.018 / span).min((t1 - t0) * 0.25);
                    let joint = (b - a) * 0.055;
                    face(mesh, t0, t1 - seam, a, b - joint, stone_color);
                    face(mesh, t1 - seam, t1, a, b - joint, tint(stone, 0.43));
                    face(mesh, t0, t1, b - joint, b, tint(stone, 0.40));
                    if row + 1 == course_count {
                        face(mesh, t0, t1, 0.87, 0.90, GOLD);
                        face(mesh, t0, t1, 0.90, 0.95, DEEP_TEAL);
                        face(mesh, t0, t1, 0.95, 1., tint(stone, 1.08));
                    }
                }
            }
        }
    }
}

pub(crate) fn build(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Architecture {
    let mut mesh = Architecture::default();
    let mut rng = Random(grid::mix(ctx.seed, 7219, ctx.x, ctx.y));
    let palette = Palette::for_biome(layout.biome);
    let pieces = wall_pieces(layout.open);
    for piece in &pieces {
        let frame = WallFrame::new(piece);
        if frame.length > 1. {
            frame.wall(&mut mesh, &palette, &mut rng);
        } else {
            frame.post(&mut mesh, &palette);
        }
    }
    // Choose altar sites near the centre, but distribute them among obstacles.
    // A unique seeded tie-break makes the arrangement vary from room to room.
    let mut candidates: Vec<_> = layout
        .obstacles
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            (o.look != 3).then_some((i, o.x.hypot(o.y) + rng.range(0., 5.) - o.r * 2.))
        })
        .collect();
    candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
    let count = if candidates.len() >= 12 {
        4
    } else if candidates.len() >= 7 {
        3
    } else {
        2
    };
    let mut selected = Vec::new();
    for (i, _) in candidates.iter().copied() {
        let o = layout.obstacles[i];
        if selected.iter().all(|&j: &usize| {
            let other = layout.obstacles[j];
            (o.x - other.x).hypot(o.y - other.y) >= 5.
        }) {
            selected.push(i);
            if selected.len() == count {
                break;
            }
        }
    }
    for (i, _) in candidates.iter().copied() {
        if selected.len() >= 2 {
            break;
        }
        if !selected.contains(&i) {
            selected.push(i);
        }
    }
    for (i, o) in layout.obstacles.iter().enumerate() {
        let origin = [o.x, height(terrain, o.x, o.y), o.y];
        if selected.contains(&i) {
            altar(&mut mesh, origin, o.r, &palette);
        } else {
            match o.look {
                1 => rock(&mut mesh, origin, o.r, &palette, &mut rng),
                2 => tree(&mut mesh, origin, o.r, &palette, &mut rng),
                3 => crystal(&mut mesh, origin, o.r, &palette, &mut rng),
                _ => column(&mut mesh, origin, o.r, &palette, &mut rng),
            }
        }
    }
    for platform in &layout.platforms {
        Deck::platform(platform).pave(&mut mesh, palette.stone, &mut rng);
    }
    for ramp in &layout.ramps {
        let stone = if ramp.walkable() {
            palette.stone
        } else {
            blend(palette.stone, [0.83, 0.40, 0.20], 0.50)
        };
        Deck::ramp(ramp).pave(&mut mesh, stone, &mut rng);
    }
    // The rare layout with fewer than two obstacles still has corner posts.
    // These small wall-top dishes are outside the traversal area.
    for p in pieces.iter().filter(|p| p.width.max(p.depth) < 1.) {
        if mesh.hearths.len() >= 2 {
            break;
        }
        let origin = [p.x as f32, WALL_HEIGHT, p.y as f32];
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
        );
        mesh.hearths.push(add(origin, [0., 0.04, 0.]));
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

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
            assert!(mesh.positions.len() <= 180_000);
            assert!(mesh.indices.len() <= 120_000);
            assert_eq!(mesh.positions.len(), mesh.colors.len());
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
    fn paved_ramps_and_platforms_preserve_the_collision_surface() {
        let check = |deck: Deck, bounds: [f32; 4], plane: &dyn Fn(f32, f32) -> f32| {
            let mut mesh = Architecture::default();
            deck.pave(&mut mesh, Palette::for_biome(3).stone, &mut Random(19));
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
            check(Deck::ramp(&ramp), bounds, &|x, z| {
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
            check(Deck::platform(&platform), bounds, &|_, _| height);
        }
    }

    #[test]
    fn stone_wall_stays_within_the_collision_footprint() {
        let palette = Palette::for_biome(3);
        for piece in wall_pieces(0) {
            let frame = WallFrame::new(&piece);
            let mut mesh = Architecture::default();
            if frame.length > 1. {
                frame.wall(&mut mesh, &palette, &mut Random(19));
            } else {
                frame.post(&mut mesh, &palette);
            }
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
