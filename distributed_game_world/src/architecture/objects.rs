use super::{trees::Plant, *};

pub(super) fn column(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let stone = tint(palette.stone, rng.range(0.84, 1.09));
    let angle = rng.range(0., TAU);
    let shadow = tint(stone, 0.55);
    if rng.sample() < 0.48 {
        // Square piers have a broad, chamfered plinth and a lintel-like
        // capital. Their eroded profile breaks up rows of round columns.
        let sides = 4;
        mesh.lathe_tagged(
            origin,
            &[
                (-0.10, r * 0.98, shadow, Surface::Masonry),
                (0.20, r * 0.98, stone, Surface::Masonry),
                (0.33, r * 0.80, tint(stone, 1.10), Surface::Masonry),
                (0.48, r * 0.76, stone, Surface::Masonry),
                (0.56, r * 0.64, shadow, Surface::Masonry),
                (0.70, r * 0.64, stone, Surface::Masonry),
                (1.84, r * 0.64, tint(stone, 0.95), Surface::Masonry),
                (1.95, r * 0.74, stone, Surface::Masonry),
                (2.08, r * 0.79, tint(stone, 1.10), Surface::Masonry),
                (2.16, r * 0.83, shadow, Surface::Masonry),
                (2.31, r * 0.91, stone, Surface::Masonry),
                (2.40, r * 0.79, tint(stone, 1.13), Surface::Masonry),
            ],
            sides,
            angle,
            0.,
        );
        // Square-pier relief follows the face rather than projecting
        // past its original circle.
        let axis = angle + TAU / 8.;
        let face_radius = r * 0.64 * std::f32::consts::FRAC_1_SQRT_2;
        for i in 0..4 {
            let a = axis + i as f32 * TAU / 4.;
            let (s, c) = a.sin_cos();
            let at = |u: f32, h: f32, relief: f32| {
                add(
                    origin,
                    [
                        (face_radius + relief) * c - u * s,
                        h,
                        (face_radius + relief) * s + u * c,
                    ],
                )
            };
            let w = r * 0.14;
            mesh.face_as(
                &[
                    at(w, 0.89, 0.008),
                    at(-w, 0.89, 0.008),
                    at(-w, 1.68, 0.008),
                    at(w, 1.68, 0.008),
                ],
                tint(stone, 0.64),
                Surface::Masonry,
            );
            mesh.face_as(
                &[
                    at(0., 1.07, 0.012),
                    at(-w * 0.58, 1.28, 0.012),
                    at(0., 1.49, 0.012),
                    at(w * 0.58, 1.28, 0.012),
                ],
                blend(palette.moss, stone, 0.46),
                Surface::Masonry,
            );
        }
        return;
    }
    let mut lay = |side: &[(f32, f32)], stones| {
        let side: Vec<_> = side.iter().map(|&(y, part)| (y, r * part)).collect();
        course(mesh, origin, &side, stones, stone);
    };
    lay(
        &[(-0.04, 0.98), (0.17, 0.98), (0.19, 0.965), (0.19, 0.78)],
        8,
    );
    lay(
        &[(0.19, 0.86), (0.37, 0.86), (0.39, 0.845), (0.39, 0.60)],
        7,
    );
    lay(
        &[
            (0.39, 0.70),
            (0.43, 0.745),
            (0.50, 0.745),
            (0.55, 0.70),
            (0.57, 0.63),
        ],
        4,
    );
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
            (1.93, r * 0.58, stone),
            (1.97, r * 0.64, stone),
            (2.02, r * 0.64, stone),
            (2.05, r * 0.60, stone),
            (2.10, r * 0.61, stone),
            (2.17, r * 0.68, stone),
            (2.25, r * 0.83, stone),
            (2.28, r * 0.95, stone),
            (2.38, r * 0.95, stone),
            (2.4, r * 0.93, stone),
        ],
        36,
        angle,
        0.,
    );
    for _ in 0..2 {
        ivy(mesh, origin, r, palette, rng);
    }
}

/// A stem of ivy that winds up a round column from the ground, and its leaves.
fn ivy(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let start = rng.range(0., TAU);
    let turn = if rng.sample() < 0.5 { 0.075 } else { -0.075 };
    let top = rng.range(1.0, 1.85);
    // How far out the column is at a height: its steps, then the shaft.
    let wide = |y: f32| match y {
        ..0.19 => 0.975,
        ..0.39 => 0.86,
        ..0.57 => 0.745,
        _ => 0.65 - 0.085 * (y - 0.74).max(0.),
    };
    let count = (top / 0.045) as usize;
    let mut a = start;
    let joints: Vec<(Point, f32)> = (0..=count)
        .map(|i| {
            a += turn * rng.range(0.3, 1.7);
            let y = 0.045 * i as f32;
            let (s, c) = a.sin_cos();
            let far = r * wide(y) + 0.006;
            (add(origin, [far * c, y, far * s]), a)
        })
        .collect();
    let points: Vec<_> = joints.iter().step_by(2).map(|&(p, _)| p).collect();
    let radii: Vec<_> = (0..=count)
        .step_by(2)
        .map(|i| 0.009 - 0.006 * i as f32 / count as f32)
        .collect();
    let bark = blend(palette.moss, [0.16, 0.11, 0.07], 0.8);
    mesh.with_surface(Surface::Foliage, |mesh| {
        curved_limb(mesh, &points, &radii, 3, bark);
    });
    for (i, &(at, a)) in joints.iter().enumerate().skip(5) {
        let old = 1. - i as f32 / count as f32;
        let (s, c) = a.sin_cos();
        let out = [c, 0., s];
        for side in [-1., 1.] {
            if rng.sample() > 0.45 + 0.5 * old {
                continue;
            }
            // It hangs from its stalk, away from the stem, with its face to the light.
            let hang = side * rng.range(0.4, 1.7);
            let along = [-s * hang.sin(), -hang.cos(), c * hang.sin()];
            let face = unit(add(out, [0., rng.range(0.1, 0.7), 0.]));
            let across = unit(cross(face, along));
            let along = cross(across, face);
            let long = rng.range(0.045, 0.062) + 0.035 * old;
            let foot = add(at, add(scaled(out, 0.022), scaled(along, 0.03)));
            let color = tint(palette.moss, rng.range(0.30, 0.55) + 0.25 * (1. - old));
            let first = mesh.positions.len() as u32 / 3;
            let mut emit = |u: f32, v: f32, up: f32, tone: f32| {
                let flat = add(scaled(along, u * long), scaled(across, v * long));
                mesh.positions
                    .extend(add(foot, add(flat, scaled(face, up * long))));
                mesh.colors.extend(tint(color, tone));
                mesh.materials.push(Surface::Foliage);
            };
            emit(0.38, 0., 0.10, 1.25);
            // Five points, the middle one the longest, and between them bays.
            for [u, v] in LOBES {
                emit(u, v, -0.10 * v.abs(), 0.92);
            }
            for j in 0..LOBES.len() as u32 {
                let next = first + 1 + (j + 1) % LOBES.len() as u32;
                mesh.indices.extend([first, next, first + 1 + j]);
            }
        }
    }
}

/// The outline of a leaf of ivy, along it from its stalk and across.
const LOBES: [[f32; 2]; 9] = [
    [-0.14, 0.27],
    [0.13, 0.47],
    [0.38, 0.60],
    [0.54, 0.35],
    [1., 0.],
    [0.54, -0.35],
    [0.38, -0.60],
    [0.13, -0.47],
    [-0.14, -0.27],
];

/// Blocks laid in a ring with open joints. `side` climbs the outside and may
/// turn in over the top, as (height, radius).
fn course(mesh: &mut Mesh, origin: Point, side: &[(f32, f32)], stones: usize, stone: Color) {
    const JOINT: f32 = 0.004;
    const WORN: f32 = 0.013;
    let reach = side.iter().fold(0_f32, |far, (_, r)| far.max(*r));
    let arc = TAU / stones as f32;
    let steps = (48 / stones).max(2);
    // Each block falls back toward the joints at its ends.
    let mut across = vec![(JOINT / reach, WORN)];
    let first = (JOINT + WORN) / reach;
    across.extend((0..=steps).map(|k| (first + (arc - 2. * first) * k as f32 / steps as f32, 0.)));
    across.push((arc - JOINT / reach, WORN));
    // The dark behind the joints, also below a flat top.
    let top = side.iter().fold(f32::MIN, |top, (y, _)| top.max(*y));
    let bed: Vec<_> = side
        .iter()
        .map(|&(y, r)| (y.min(top - 0.02), r - 0.02, tint(stone, 0.35)))
        .collect();
    mesh.lathe(origin, &bed, 36, 0., 0.);
    for i in 0..stones {
        let turn = arc * (i as f32 + 0.5 * (stones % 2) as f32);
        let paint = tint(stone, 0.84 + 0.07 * ((i * 7 + stones) % 5) as f32);
        let at = |(y, r): (f32, f32), (a, back): (f32, f32)| {
            let (s, c) = (turn + a).sin_cos();
            add(origin, [(r - back) * c, y, (r - back) * s])
        };
        for rise in side.windows(2) {
            for along in across.windows(2) {
                mesh.face(
                    &[
                        at(rise[0], along[0]),
                        at(rise[1], along[0]),
                        at(rise[1], along[1]),
                        at(rise[0], along[1]),
                    ],
                    paint,
                );
            }
        }
    }
}

pub(super) fn altar(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette) {
    const IRON: Color = [0.25, 0.21, 0.18];
    const SOOT: Color = [0.022, 0.019, 0.017];
    let mut lay = |side: &[(f32, f32)], stones| {
        let side: Vec<_> = side.iter().map(|&(y, part)| (y, r * part)).collect();
        course(mesh, origin, &side, stones, palette.stone);
    };
    lay(
        &[(-0.04, 0.99), (0.15, 0.99), (0.17, 0.975), (0.17, 0.78)],
        10,
    );
    lay(
        &[(0.17, 0.86), (0.33, 0.86), (0.35, 0.845), (0.35, 0.60)],
        9,
    );
    lay(
        &[
            (0.35, 0.70),
            (0.39, 0.735),
            (0.45, 0.735),
            (0.49, 0.70),
            (0.51, 0.655),
        ],
        6,
    );
    for (k, stones) in [7, 6, 7].into_iter().enumerate() {
        let foot = 0.51 + 0.33 * k as f32;
        let wide = 0.64 - 0.022 * k as f32;
        lay(
            &[
                (foot, wide - 0.010),
                (foot + 0.012, wide),
                (foot + 0.32, wide - 0.022),
                (foot + 0.33, wide - 0.032),
            ],
            stones,
        );
    }
    lay(
        &[
            (1.50, 0.565),
            (1.54, 0.60),
            (1.60, 0.665),
            (1.63, 0.70),
            (1.78, 0.70),
            (1.80, 0.685),
            (1.80, 0.28),
        ],
        5,
    );
    // An iron bowl on a foot, its rim rolled over. The reversed inward slope
    // leads to the bed of coals, where the renderer places the flames.
    let iron = [
        (1.79, 0.34),
        (1.83, 0.34),
        (1.86, 0.23),
        (1.93, 0.21),
        (1.98, 0.30),
        (2.05, 0.47),
        (2.13, 0.62),
        (2.22, 0.74),
        (2.30, 0.815),
        (2.335, 0.845),
        (2.36, 0.84),
        (2.368, 0.81),
    ];
    let sooty = [(2.35, 0.775), (2.24, 0.66), (2.14, 0.49), (2.09, 0.)];
    let bowl: Vec<_> = (iron.map(|at| (at, IRON)).into_iter())
        .chain(sooty.map(|at| (at, SOOT)))
        .map(|((y, part), color)| (y, r * part, color, Surface::Metal))
        .collect();
    mesh.lathe_tagged(origin, &bowl, 48, 0., 0.);
    // Three charred billets nest above the coals just below the rim.
    for j in 0..3 {
        let (s, c) = (TAU * j as f32 / 3. + 0.43).sin_cos();
        let end = |t: f32, h| add(origin, [r * (t * c - 0.15 * s), h, r * (t * s + 0.15 * c)]);
        mesh.limb_as(
            end(-0.47, 2.21),
            end(0.41, 2.32),
            [0.066, 0.051],
            SOOT,
            6,
            Surface::Timber,
        );
    }
    mesh.hearths.push(FireBowl {
        origin: add(origin, [0., 2.256, 0.]),
        radius: r * 0.68,
    });
}

fn roots(mesh: &mut Mesh, origin: Point, r: f32, trunk: Color, angle: f32, rng: &mut Random) {
    // Buttress roots curve from the lower trunk into the ground within the
    // reserved collision footprint. Broad shoulders break the circular base.
    for i in 0..6 {
        let a = angle + TAU * i as f32 / 6. + rng.range(-0.18, 0.18);
        let (s, c) = a.sin_cos();
        let shoulder = add(origin, [c * r * 0.21, 0.62, s * r * 0.21]);
        let elbow = add(origin, [c * r * 0.58, 0.13, s * r * 0.58]);
        let tip = add(origin, [c * r * 0.91, -0.015, s * r * 0.91]);
        mesh.limb_as(
            shoulder,
            elbow,
            [r * 0.23, r * 0.13],
            trunk,
            5,
            Surface::Timber,
        );
        mesh.limb_as(
            elbow,
            tip,
            [r * 0.13, r * 0.025],
            tint(trunk, 0.84),
            4,
            Surface::Timber,
        );
    }
}

// A curved woody axis shares its complete joint rings. This keeps the
// branch continuous where its direction changes and avoids duplicating
// four vertices for every side of every fork.
pub(super) fn curved_limb(
    mesh: &mut Mesh,
    points: &[Point],
    radii: &[f32],
    sides: usize,
    color: Color,
) {
    let first = (mesh.positions.len() / 3) as u32;
    for (i, (&center, &radius)) in points.iter().zip(radii).enumerate() {
        let direction = unit(add(
            points[(i + 1).min(points.len() - 1)],
            scaled(points[i.saturating_sub(1)], -1.),
        ));
        let reference = if direction[1].abs() > 0.9 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        let u = unit(cross(direction, reference));
        let v = cross(u, direction);
        for j in 0..sides {
            let (s, c) = (TAU * j as f32 / sides as f32).sin_cos();
            mesh.positions
                .extend(add(center, scaled(add(scaled(u, c), scaled(v, s)), radius)));
            mesh.colors.extend(tint(
                color,
                0.80 + 0.25 * (j % 3) as f32 / 2. + 0.06 * i as f32,
            ));
            mesh.materials.push(Surface::Timber);
        }
    }
    let sides = sides as u32;
    for i in 0..points.len() as u32 - 1 {
        for j in 0..sides {
            let a = first + i * sides + j;
            let b = first + i * sides + (j + 1) % sides;
            mesh.indices
                .extend([a, a + sides, b + sides, a, b + sides, b]);
        }
    }
    let cap = first + (points.len() as u32 - 1) * sides;
    for j in 1..sides - 1 {
        mesh.indices.extend([cap, cap + j, cap + j + 1]);
    }
}

// Rounded perimeter, raised midrib and curled shoulders give each blade
// a layered silhouette from both below and above. Oak has broader lobes;
// birch tapers to a fine point, and acacia keeps the narrow leaflet shape.
fn canopy_leaf(
    mesh: &mut Mesh,
    center: Point,
    angle: f32,
    dimensions: [f32; 3],
    color: Color,
    form: Plant,
) {
    let [length, width, pitch] = dimensions;
    let (s, c) = angle.sin_cos();
    let (base_width, tip_width) = match form {
        Plant::Acacia => (0.72, 0.61),
        Plant::Oak => (0.90, 0.82),
        Plant::Birch => (0.99, 0.43),
        _ => (0.82, 0.71),
    };
    let boundary = [
        [-0.50, 0., 0.01, 0.72],
        [-0.25, base_width, -0.13, 0.91],
        [0.10, tip_width, -0.19, 0.88],
        [0.54, 0., 0.14, 1.16],
        [0.13, -tip_width * 0.92, -0.11, 0.99],
        [-0.27, -base_width * 0.86, -0.05, 0.83],
    ];
    let index = (mesh.positions.len() / 3) as u32;
    let mut emit = |[along, across, curl, tone]: [f32; 4]| {
        mesh.positions.extend(add(
            center,
            [
                c * along * length - s * across * width,
                along * length * pitch + curl * width,
                s * along * length + c * across * width,
            ],
        ));
        mesh.colors.extend(tint(color, tone));
        mesh.materials.push(Surface::Foliage);
    };
    for (i, p) in boundary.into_iter().enumerate() {
        emit(p);
        if form == Plant::Oak && i == 1 {
            emit([-0.055, 0.59, -0.09, 0.91]);
        } else if form == Plant::Oak && i == 4 {
            emit([-0.053, -0.56, -0.10, 0.90]);
        }
    }
    emit([-0.035, 0., 0.43, 1.08]);
    let sides = if form == Plant::Oak { 8 } else { 6 };
    for i in 0..sides {
        mesh.indices
            .extend([index + i, index + (i + 1) % sides, index + sides]);
    }
}

struct BroadCanopy {
    form: Plant,
    colors: [Color; 2],
}

// Small folded leaflets share a real petiole. Their edges fold away from
// the centre line, so the broad outline survives without a large flat face.
fn leaflet(mesh: &mut Mesh, root: Point, angle: f32, dimensions: [f32; 3], color: Color) {
    let [length, width, pitch] = dimensions;
    let (s, c) = angle.sin_cos();
    let direction = [c * length, pitch * length, s * length];
    let shoulder = add(root, scaled(direction, 0.46));
    let side = [-s * width, -width * 0.38, c * width];
    let index = mesh.positions.len() as u32 / 3;
    for (point, tone) in [
        (root, 0.77),
        (add(shoulder, side), 0.88),
        (add(root, direction), 1.14),
        (add(shoulder, [-side[0], side[1] * 0.61, -side[2]]), 1.02),
    ] {
        mesh.positions.extend(point);
        mesh.colors.extend(tint(color, tone));
        mesh.materials.push(Surface::Foliage);
    }
    mesh.indices
        .extend([index, index + 1, index + 2, index, index + 2, index + 3]);
}

impl BroadCanopy {
    // Two overlapping branched sprays start at the actual twig tip. Paired
    // leaflets fill the shaded interior, with smaller scalloped/curling
    // blades at their growing points. The central petioles are emitted as
    // part of the leaf group, so they shed along with it in winter or fire.
    fn spray(&self, mesh: &mut Mesh, center: Point, angle: f32, shape: [f32; 3], rng: &mut Random) {
        let [radius, rise, size] = shape;
        let [shade, sun] = self.colors;
        for layer in 0..2 {
            let a = angle + (layer as f32 - 0.5) * 2.55 + rng.range(-0.22, 0.22);
            let (s, c) = a.sin_cos();
            let length = radius * rng.range(0.94, 1.23);
            let lift = if layer == 0 {
                -0.34 * rise
            } else {
                0.68 * rise
            };
            let axis = |t: f32| add(center, [c * length * t, lift * t, s * length * t]);
            let stem = [-s * 0.013, 0., c * 0.013];
            mesh.face_as(
                &[
                    add(axis(0.), stem),
                    add(axis(1.), stem),
                    add(axis(1.), scaled(stem, -1.)),
                    add(axis(0.), scaled(stem, -1.)),
                ],
                tint(shade, 0.74),
                Surface::Foliage,
            );
            let width = match self.form {
                Plant::Acacia => 0.30,
                Plant::Birch => 0.40,
                _ => 0.48,
            };
            for (j, t) in [0.13, 0.38, 0.65].into_iter().enumerate() {
                for side in [-1., 1.] {
                    let root = axis(t + side * 0.025);
                    let blade_angle = a + side * rng.range(0.74, 1.37);
                    let blade_length = size * (1.02 - 0.15 * t) * rng.range(0.87, 1.10);
                    let color = blend(shade, sun, 0.20 + 0.40 * t + 0.18 * layer as f32);
                    leaflet(
                        mesh,
                        root,
                        blade_angle,
                        [
                            blade_length,
                            blade_length * width * rng.range(0.84, 1.07),
                            lift * 0.27 + rng.range(-0.46, 0.48),
                        ],
                        tint(color, rng.range(0.88, 1.10)),
                    );
                }
                // Turn the two upper growing points out into the light.
                if j == 1 {
                    let tip_angle = a + (layer as f32 - 0.5) * 1.4;
                    let blade = size * rng.range(0.69, 0.85);
                    let pitch = rng.range(0.26, 0.66);
                    leaflet(
                        mesh,
                        axis(t),
                        tip_angle,
                        [blade, blade * width, pitch],
                        tint(sun, 0.91),
                    );
                }
            }
            let blade = size * rng.range(0.66, 0.87);
            let pitch = rng.range(-0.13, 0.52);
            canopy_leaf(
                mesh,
                add(
                    axis(0.87),
                    [c * blade * 0.50, pitch * blade * 0.50, s * blade * 0.50],
                ),
                a,
                [blade, blade * width, pitch],
                sun,
                self.form,
            );
        }
    }
}

// Cut two pairs of side shoots into a folded spray. The central ridge
// catches snow while the pointed side shoots shade the tier below.
fn needle_spray(mesh: &mut Mesh, root: Point, angle: f32, length: f32, pitch: f32, color: Color) {
    let (s, c) = angle.sin_cos();
    let index = (mesh.positions.len() / 3) as u32;
    // Distance along the twig, across it, above it and pigment lightness.
    for (along, side, lift, tone) in [
        (0., 0., 0., 0.61),
        (0.54, 0.34, -0.10, 0.89),
        (0.52, 0.15, -0.04, 0.76),
        (0.82, 0.22, 0.01, 1.08),
        (1., 0., 0.12, 1.25),
        (0.79, -0.23, -0.04, 1.02),
        (0.53, -0.14, -0.05, 0.80),
        (0.56, -0.35, -0.14, 0.95),
        (0.36, 0., 0.09, 1.01),
    ] {
        let offset = [
            along * c - side * s,
            lift + pitch * along,
            along * s + side * c,
        ];
        mesh.positions.extend(add(root, scaled(offset, length)));
        mesh.colors.extend(tint(color, tone));
        mesh.materials.push(Surface::Foliage);
    }
    for i in 0..8 {
        mesh.indices
            .extend([index + i, index + (i + 1) % 8, index + 8]);
    }
}

// Heavy lower boughs bow down before turning back towards the light.
// Each pair of sprays sprouts directly from a point on the woody axis.
fn pine_bough(
    mesh: &mut Mesh,
    start: Point,
    angle: f32,
    size: f32,
    color: Color,
    trunk: Color,
    rng: &mut Random,
) {
    let (s, c) = angle.sin_cos();
    let fall = rng.range(0.11, 0.20);
    let middle = [c * 0.56, -fall, s * 0.56];
    let elbow = add(start, scaled(middle, size));
    let end = add(start, scaled([c, 0.12 - fall, s], size));
    mesh.limb_as(
        start,
        elbow,
        [size * 0.038, size * 0.022],
        trunk,
        3,
        Surface::Timber,
    );
    mesh.limb_as(
        elbow,
        end,
        [size * 0.022, size * 0.006],
        trunk,
        3,
        Surface::Timber,
    );
    for (t, extent, offset) in [(0.25, 0.78, 0.94), (0.82, 0.67, 0.63)] {
        for side in [-1., 1.] {
            let root = add(start, scaled(middle, size * (t + rng.range(-0.07, 0.07))));
            needle_spray(
                mesh,
                root,
                angle + side * (offset + rng.range(-0.14, 0.14)),
                size * extent * rng.range(0.89, 1.11),
                rng.range(-0.18, 0.04),
                tint(color, rng.range(0.76, 1.08)),
            );
        }
    }
    needle_spray(
        mesh,
        elbow,
        angle,
        size * 0.69,
        rng.range(0.12, 0.27),
        tint(color, 1.08),
    );
}

fn conifer(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let height = rng.range(7.0, 8.9);
    let trunk = tint(BARK, rng.range(0.83, 1.12));
    let angle = rng.range(0., TAU);
    let (s, c) = angle.sin_cos();
    let at = |t: f32| add(origin, [c * t * t * 0.37, height * t, s * t * t * 0.37]);
    let radii = [r * 0.66, r * 0.45, r * 0.31, r * 0.18, r * 0.08, 0.022];
    for (i, radii) in radii.windows(2).enumerate() {
        mesh.limb_as(
            at(i as f32 / 5.),
            at((i + 1) as f32 / 5.),
            [radii[0], radii[1]],
            trunk,
            7,
            Surface::Timber,
        );
    }
    roots(mesh, origin, r, trunk, angle, rng);
    let spread = rng.range(1.60, 2.25);
    let color = blend(palette.leaves, [0.20, 0.52, 0.39], 0.58);
    // Stagger successive whorls and leave the first two metres clear.
    let base = (3. / height).max(0.38);
    for (layer, n) in [6, 6, 5, 5, 4, 4, 3, 3].into_iter().enumerate() {
        let t = layer as f32 / 8.;
        let start = at(base + (0.95 - base) * layer as f32 / 7.);
        let size = spread * (1. - t).powf(0.82);
        for j in 0..n {
            let a =
                angle + layer as f32 * 2.399 + j as f32 * TAU / n as f32 + rng.range(-0.18, 0.18);
            let size = size * rng.range(0.74, 1.16);
            pine_bough(
                mesh,
                start,
                a,
                size,
                tint(color, 0.88 + 0.27 * t),
                trunk,
                rng,
            );
        }
    }
    for i in 0..3 {
        needle_spray(
            mesh,
            at(0.95),
            angle + TAU * i as f32 / 3.,
            0.34,
            1.27,
            tint(color, 1.15),
        );
    }
}

pub(super) fn tree_for_region(
    mesh: &mut Mesh,
    origin: Point,
    r: f32,
    region: Region,
    palette: &Palette,
    rng: &mut Random,
) -> Plant {
    let form = Plant::of(region, rng);
    if form.evergreen() {
        conifer(mesh, origin, r, palette, rng);
        return form;
    }
    let variety = rng.sample();
    let (height, spread, crown_depth, leaf_scale) = match form {
        Plant::Acacia => (rng.range(4.5, 5.8), rng.range(2.25, 3.00), 0.34, 0.22),
        Plant::Oak => (rng.range(6.1, 7.7), rng.range(2.05, 2.65), 0.59, 0.24),
        Plant::Birch => (rng.range(6.4, 7.9), rng.range(1.60, 2.10), 0.67, 0.23),
        _ => (rng.range(5.1, 6.8), rng.range(1.95, 2.55), 0.49, 0.24),
    };
    let lean = rng.range(0., TAU);
    let (s, c) = lean.sin_cos();
    let crook = if form == Plant::Birch {
        rng.range(0.16, 0.39)
    } else {
        rng.range(0.28, 0.71)
    };
    let lower = add(origin, [c * crook * 0.38, height * 0.37, s * crook * 0.38]);
    let fork = add(origin, [c * crook, height * 0.59, s * crook]);
    let top = add(origin, [c * crook * 1.12, height, s * crook * 1.12]);
    let trunk = if form == Plant::Birch {
        tint([0.79, 0.76, 0.65], rng.range(0.93, 1.08))
    } else {
        tint(BARK, rng.range(0.86, 1.17))
    };
    let slender = if form == Plant::Birch { 0.84 } else { 1. };
    curved_limb(
        mesh,
        &[origin, lower, fork, top],
        &[
            r * 0.69 * slender,
            r * 0.42 * slender,
            r * 0.22 * slender,
            r * 0.04,
        ],
        8,
        trunk,
    );
    roots(mesh, origin, r, trunk, lean, rng);

    let colors = match form {
        Plant::Acacia => [[0.24, 0.38, 0.13], [0.62, 0.72, 0.26]],
        Plant::Oak => [[0.12, 0.32, 0.18], [0.39, 0.66, 0.24]],
        Plant::Birch => [[0.19, 0.40, 0.17], [0.72, 0.85, 0.35]],
        Plant::Elm if variety < 0.18 => [[0.47, 0.29, 0.10], [0.95, 0.67, 0.20]],
        Plant::Elm if variety < 0.27 => [[0.51, 0.25, 0.23], [0.95, 0.65, 0.57]],
        _ => [
            blend(palette.leaves, [0.14, 0.32, 0.10], 0.53),
            blend(palette.leaves, [0.68, 0.86, 0.29], 0.34),
        ],
    };
    let crown = BroadCanopy { form, colors };
    let branches = if form == Plant::Oak || form == Plant::Birch {
        4
    } else {
        4 + (rng.sample() * 2.) as usize
    };
    for i in 0..branches {
        let tier = i as f32 / (branches - 1) as f32;
        let a = lean + TAU * i as f32 / branches as f32 + rng.range(-0.29, 0.29);
        let (s, c) = a.sin_cos();
        let (start, taper, y) = match form {
            Plant::Birch => (
                add(fork, scaled(add(top, scaled(fork, -1.)), 0.48 * tier)),
                1. - tier * 0.36,
                height * (0.72 + 0.23 * tier + rng.range(-0.04, 0.02)),
            ),
            Plant::Acacia => (
                if i % 2 == 0 { lower } else { fork },
                1.,
                height * rng.range(0.79, 0.93),
            ),
            _ => (
                if i % 2 == 0 { lower } else { fork },
                1.,
                height * rng.range(0.72, 0.93),
            ),
        };
        let reach = spread * taper * rng.range(0.75, 1.05);
        let elbow = add(
            start,
            [
                c * reach * 0.38,
                (origin[1] + y - start[1]) * 0.63,
                s * reach * 0.38,
            ],
        );
        let tip = add(origin, [c * reach, y, s * reach]);
        curved_limb(
            mesh,
            &[start, elbow, tip],
            &[r * 0.24 * slender, r * 0.14 * slender, r * 0.045],
            4,
            trunk,
        );
        let depth = spread * crown_depth * rng.range(0.82, 1.12);
        let blade = (spread * leaf_scale).min(0.61);
        // Opposed secondary boughs fork along the primary branch, rather
        // than all bursting out of one point at its extremity.
        for j in 0..2 {
            let offset_angle = a + (j as f32 - 0.5) * 2.05 + rng.range(-0.19, 0.19);
            let (ts, tc) = offset_angle.sin_cos();
            let anchor = add(
                elbow,
                scaled(add(tip, scaled(elbow, -1.)), 0.30 + 0.37 * j as f32),
            );
            let length = spread * taper * rng.range(0.28, 0.45);
            let lift = depth * rng.range(0.04, 0.45);
            let joint = add(
                anchor,
                [tc * length * 0.48, lift * 0.38, ts * length * 0.48],
            );
            let twig = add(anchor, [tc * length, lift, ts * length]);
            curved_limb(
                mesh,
                &[anchor, joint, twig],
                &[r * 0.065, r * 0.032, 0.012],
                3,
                trunk,
            );
            crown.spray(
                mesh,
                twig,
                offset_angle,
                [spread * rng.range(0.27, 0.34) * taper, depth * 0.66, blade],
                rng,
            );
        }
        crown.spray(
            mesh,
            tip,
            a,
            [spread * 0.32 * taper, depth * 0.84, blade * 0.90],
            rng,
        );
    }
    // The leader disappears into a compact central spray. Acacia has a
    // low umbrella; the taller forms retain an offset, lifted crown top.
    let summit = if form == Plant::Acacia { 1 } else { 2 };
    for j in 0..summit {
        let a = lean + j as f32 * TAU / 2.4;
        let (s, c) = a.sin_cos();
        let distance = if form == Plant::Birch { 0.20 } else { 0.29 };
        let tip = add(top, [c * spread * distance, -0.21, s * spread * distance]);
        curved_limb(mesh, &[top, tip], &[r * 0.04, 0.014], 3, trunk);
        crown.spray(
            mesh,
            tip,
            a,
            [
                spread * 0.30,
                spread * crown_depth * 0.60,
                (spread * leaf_scale).min(0.59),
            ],
            rng,
        );
    }
    form
}

/// Crystals on a low rock that they have broken out of.
pub(super) fn crystal(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, seed: u32) {
    let half = [r * 0.98, 0.55, r * 0.92];
    let center = add(origin, [0., -0.08, 0.]);
    geology::stone(mesh, center, half, 0.2, 10, palette.rock, seed);
    outcrop(mesh, add(origin, [0., 0.38, 0.]), 2.1, seed ^ 0x51);
}

#[cfg(test)]
mod tree_tests {
    use super::*;

    #[test]
    fn broadleaf_crowns_have_fine_silhouettes_and_bounded_layered_volume() {
        for region in [Region::Steppe, Region::Forest, Region::Meadow] {
            let mut broadleaf = 0;
            for seed in 0..24 {
                let mut mesh = Mesh::default();
                let crown = tree_for_region(
                    &mut mesh,
                    [0.; 3],
                    0.86,
                    region,
                    &Palette::for_region(region),
                    &mut Random::new(seed),
                );
                if crown.evergreen() {
                    continue;
                }
                broadleaf += 1;
                let positions = mesh.positions.as_chunks::<3>().0;
                let foliage: Vec<_> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|face| mesh.materials[face[0] as usize] == Surface::Foliage)
                    .collect();
                assert!(
                    (500..=1200).contains(&foliage.len()),
                    "{region:?}:{seed}: {} foliage faces",
                    foliage.len()
                );
                assert!(mesh.indices.len() / 3 < 2600, "{region:?}:{seed}");
                let mut bottom = f32::INFINITY;
                let mut top = f32::NEG_INFINITY;
                for face in foliage {
                    let points = face.map(|i| positions[i as usize]);
                    let area_normal = cross(
                        add(points[1], scaled(points[0], -1.)),
                        add(points[2], scaled(points[0], -1.)),
                    );
                    let area = 0.5 * area_normal.iter().map(|v| v * v).sum::<f32>().sqrt();
                    assert!(area < 0.14, "large foliage face {region:?}:{seed}: {area}");
                    for i in 0..3 {
                        let a = points[i];
                        let b = points[(i + 1) % 3];
                        let delta = add(a, scaled(b, -1.));
                        let length = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
                        assert!(
                            length < 0.79 || area < 0.024,
                            "large leaf face {region:?}:{seed}: {length}"
                        );
                        bottom = bottom.min(a[1]);
                        top = top.max(a[1]);
                    }
                }
                assert!(
                    bottom > 2.1 && top - bottom > 0.55,
                    "{region:?}:{seed}: [{bottom}, {top}]"
                );
            }
            assert!(broadleaf > 12);
        }
    }
}
