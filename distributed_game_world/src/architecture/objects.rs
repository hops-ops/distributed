use super::*;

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
    let pedestal = [
        (-0.04, r * 0.98, stone, Surface::Masonry),
        (0.14, r * 0.98, stone, Surface::Masonry),
        (0.21, r * 0.88, tint(stone, 1.15), Surface::Masonry),
        (0.39, r * 0.88, stone, Surface::Masonry),
        (0.44, r * 0.91, shadow, Surface::Masonry),
        (0.50, r * 0.91, GOLD, Surface::Metal),
        (0.57, r * 0.67, stone, Surface::Masonry),
    ];
    mesh.lathe_tagged(origin, &pedestal, 12, angle, 0.);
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
    mesh.lathe_tagged(
        origin,
        &[
            (1.93, r * 0.60, stone, Surface::Masonry),
            (1.99, r * 0.69, stone, Surface::Masonry),
            (2.04, r * 0.69, BRONZE, Surface::Metal),
            (2.15, r * 0.73, TEAL, Surface::Roof),
            (2.19, r * 0.75, GOLD, Surface::Metal),
            (2.30, r * 0.96, stone, Surface::Masonry),
            (2.36, r * 0.96, stone, Surface::Masonry),
            (2.4, r * 0.86, tint(stone, 1.07), Surface::Masonry),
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
        mesh.face_as(
            &[
                at(-r * 0.10, 0.30),
                at(0., 0.23),
                at(r * 0.10, 0.30),
                at(0., 0.39),
            ],
            TEAL,
            Surface::Roof,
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
            mesh.face_as(
                &[
                    root,
                    add(root, [c * 0.025, -0.11, s * 0.025]),
                    tip,
                    add(tip, [-c * 0.025, 0.055, -s * 0.025]),
                ],
                tint(palette.moss, rng.range(0.75, 1.15)),
                Surface::Foliage,
            );
        }
    }
}

pub(super) fn altar(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette) {
    let stone = palette.stone;
    mesh.lathe_tagged(
        origin,
        &[
            (-0.04, r * 0.99, stone, Surface::Masonry),
            (0.16, r * 0.99, stone, Surface::Masonry),
            (0.25, r * 0.85, stone, Surface::Masonry),
            (0.40, r * 0.85, tint(stone, 0.83), Surface::Masonry),
            (0.46, r * 0.82, GOLD, Surface::Metal),
            (0.57, r * 0.68, stone, Surface::Masonry),
            (1.58, r * 0.53, stone, Surface::Masonry),
            (1.65, r * 0.59, stone, Surface::Masonry),
            (1.72, r * 0.63, DEEP_TEAL, Surface::Roof),
            (1.81, r * 0.64, TEAL, Surface::Roof),
            (1.86, r * 0.68, GOLD, Surface::Metal),
            (1.91, r * 0.55, BRONZE, Surface::Metal),
        ],
        12,
        TAU / 24.,
        0.,
    );
    // A hollow hammered bowl. The reversed inward slope leads to a dark bed
    // of coals, where the renderer places the animated flames.
    mesh.lathe_tagged(
        origin,
        &[
            (1.88, r * 0.46, BRONZE, Surface::Metal),
            (2.03, r * 0.53, BRONZE, Surface::Metal),
            (2.22, r * 0.76, tint(GOLD, 0.78), Surface::Metal),
            (2.28, r * 0.83, GOLD, Surface::Metal),
            (2.36, r * 0.83, GOLD, Surface::Metal),
            (2.36, r * 0.70, tint(GOLD, 1.12), Surface::Metal),
            (2.18, r * 0.49, BRONZE, Surface::Metal),
            (2.09, r * 0.29, [0.19, 0.09, 0.035], Surface::Rock),
        ],
        12,
        0.,
        0.,
    );
    // Three charred billets nest above the coals just below the rim.
    for j in 0..3 {
        let (s, c) = (TAU * j as f32 / 3. + 0.43).sin_cos();
        let end = |t: f32, h| add(origin, [r * (t * c - 0.15 * s), h, r * (t * s + 0.15 * c)]);
        mesh.limb_as(
            end(-0.47, 2.21),
            end(0.41, 2.32),
            [0.066, 0.051],
            [0.12, 0.065, 0.033],
            6,
            Surface::Timber,
        );
        mesh.limb_as(
            end(-0.41, 2.263),
            end(0.35, 2.368),
            [0.016, 0.009],
            [0.44, 0.09, 0.021],
            4,
            Surface::Timber,
        );
    }
    mesh.hearths.push(FireBowl {
        origin: add(origin, [0., 2.256, 0.]),
        radius: r * 0.68,
    });
    for j in 0..8 {
        let (s, c) = (TAU * j as f32 / 8.).sin_cos();
        let at = |u: f32, y: f32, relief: f32| {
            let radius = r * (0.68 - (y - 0.57) * 0.15 / 1.01 + relief);
            add(origin, [radius * c - u * s, y, radius * s + u * c])
        };
        mesh.face_as(
            &[
                at(0., 0.79, 0.002),
                at(r * 0.10, 1.06, 0.002),
                at(0., 1.35, 0.002),
                at(-r * 0.10, 1.06, 0.002),
            ],
            DEEP_TEAL,
            Surface::Roof,
        );
        mesh.face_as(
            &[
                at(0., 0.94, 0.011),
                at(r * 0.054, 1.06, 0.011),
                at(0., 1.20, 0.011),
                at(-r * 0.054, 1.06, 0.011),
            ],
            GOLD,
            Surface::Metal,
        );
    }
}

/// An irregular polyhedral volume, with tapered rings and independently
/// coloured triangles. Used for both crags and clumps of foliage.
pub(super) fn crag(
    mesh: &mut Mesh,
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
            mesh.face_as(
                &[pair[0][i], pair[1][i], pair[1][j]],
                tint(color, rng.range(0.78, 1.14)),
                Surface::Rock,
            );
            mesh.face_as(
                &[pair[0][i], pair[1][j], pair[0][j]],
                tint(color, rng.range(0.78, 1.14)),
                Surface::Rock,
            );
        }
    }
    let ring = rings.last().unwrap();
    for i in 0..sides {
        mesh.face_as(
            &[ring[i], peak, ring[(i + 1) % sides]],
            tint(top_color, rng.range(0.87, 1.13)),
            Surface::Rock,
        );
    }
    mesh.face_as(&rings[0], tint(color, 0.65), Surface::Rock);
}

pub(super) fn rock(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    let angle = rng.range(0., TAU);
    let high = (1.10 + r * 0.48).min(2.4);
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
fn curved_limb(mesh: &mut Mesh, points: &[Point], radii: &[f32], sides: usize, color: Color) {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum CrownForm {
    Acacia,
    Oak,
    Birch,
    Elm,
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
    form: CrownForm,
) {
    let [length, width, pitch] = dimensions;
    let (s, c) = angle.sin_cos();
    let (base_width, tip_width) = match form {
        CrownForm::Acacia => (0.72, 0.61),
        CrownForm::Oak => (0.90, 0.82),
        CrownForm::Birch => (0.99, 0.43),
        CrownForm::Elm => (0.82, 0.71),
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
        if form == CrownForm::Oak && i == 1 {
            emit([-0.055, 0.59, -0.09, 0.91]);
        } else if form == CrownForm::Oak && i == 4 {
            emit([-0.053, -0.56, -0.10, 0.90]);
        }
    }
    emit([-0.035, 0., 0.43, 1.08]);
    let sides = if form == CrownForm::Oak { 8 } else { 6 };
    for i in 0..sides {
        mesh.indices
            .extend([index + i, index + (i + 1) % sides, index + sides]);
    }
}

struct BroadCanopy {
    form: CrownForm,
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
                CrownForm::Acacia => 0.30,
                CrownForm::Birch => 0.40,
                CrownForm::Oak | CrownForm::Elm => 0.48,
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
) -> super::Crown {
    if region == Region::Highlands || (region == Region::Forest && rng.sample() < 0.19) {
        conifer(mesh, origin, r, palette, rng);
        return super::Crown::Evergreen;
    }
    let variety = rng.sample();
    let form = match region {
        Region::Steppe => CrownForm::Acacia,
        Region::Forest if variety < 0.72 => CrownForm::Oak,
        Region::Forest => CrownForm::Birch,
        Region::Meadow if variety > 0.78 => CrownForm::Birch,
        _ => CrownForm::Elm,
    };
    let (height, spread, crown_depth, leaf_scale) = match form {
        CrownForm::Acacia => (rng.range(4.5, 5.8), rng.range(2.25, 3.00), 0.34, 0.22),
        CrownForm::Oak => (rng.range(6.1, 7.7), rng.range(2.05, 2.65), 0.59, 0.24),
        CrownForm::Birch => (rng.range(6.4, 7.9), rng.range(1.60, 2.10), 0.67, 0.23),
        CrownForm::Elm => (rng.range(5.1, 6.8), rng.range(1.95, 2.55), 0.49, 0.24),
    };
    let lean = rng.range(0., TAU);
    let (s, c) = lean.sin_cos();
    let crook = if form == CrownForm::Birch {
        rng.range(0.16, 0.39)
    } else {
        rng.range(0.28, 0.71)
    };
    let lower = add(origin, [c * crook * 0.38, height * 0.37, s * crook * 0.38]);
    let fork = add(origin, [c * crook, height * 0.59, s * crook]);
    let top = add(origin, [c * crook * 1.12, height, s * crook * 1.12]);
    let trunk = if form == CrownForm::Birch {
        tint([0.79, 0.76, 0.65], rng.range(0.93, 1.08))
    } else {
        tint(BARK, rng.range(0.86, 1.17))
    };
    let slender = if form == CrownForm::Birch { 0.84 } else { 1. };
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
        CrownForm::Acacia => [[0.24, 0.38, 0.13], [0.62, 0.72, 0.26]],
        CrownForm::Oak => [[0.12, 0.32, 0.18], [0.39, 0.66, 0.24]],
        CrownForm::Birch => [[0.19, 0.40, 0.17], [0.72, 0.85, 0.35]],
        CrownForm::Elm if variety < 0.18 => [[0.47, 0.29, 0.10], [0.95, 0.67, 0.20]],
        CrownForm::Elm if variety < 0.27 => [[0.51, 0.25, 0.23], [0.95, 0.65, 0.57]],
        _ => [
            blend(palette.leaves, [0.14, 0.32, 0.10], 0.53),
            blend(palette.leaves, [0.68, 0.86, 0.29], 0.34),
        ],
    };
    let crown = BroadCanopy { form, colors };
    let branches = if form == CrownForm::Oak || form == CrownForm::Birch {
        4
    } else {
        4 + (rng.sample() * 2.) as usize
    };
    for i in 0..branches {
        let tier = i as f32 / (branches - 1) as f32;
        let a = lean + TAU * i as f32 / branches as f32 + rng.range(-0.29, 0.29);
        let (s, c) = a.sin_cos();
        let (start, taper, y) = match form {
            CrownForm::Birch => (
                add(fork, scaled(add(top, scaled(fork, -1.)), 0.48 * tier)),
                1. - tier * 0.36,
                height * (0.72 + 0.23 * tier + rng.range(-0.04, 0.02)),
            ),
            CrownForm::Acacia => (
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
    let summit = if form == CrownForm::Acacia { 1 } else { 2 };
    for j in 0..summit {
        let a = lean + j as f32 * TAU / 2.4;
        let (s, c) = a.sin_cos();
        let distance = if form == CrownForm::Birch { 0.20 } else { 0.29 };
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
    super::Crown::Deciduous
}

pub(super) fn crystal(mesh: &mut Mesh, origin: Point, r: f32, palette: &Palette, rng: &mut Random) {
    mesh.lathe_tagged(
        origin,
        &[
            (-0.04, r * 0.98, palette.stone, Surface::Masonry),
            (0.15, r * 0.98, palette.stone, Surface::Masonry),
            (0.26, r * 0.85, GOLD, Surface::Metal),
            (0.43, r * 0.79, palette.stone, Surface::Masonry),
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
        mesh.limb_as(
            lower,
            upper,
            [width * 0.81, width],
            TEAL,
            6,
            Surface::Crystal,
        );
        let tip = add(upper, [c * r * 0.10, width * 0.62, s * r * 0.10]);
        mesh.limb_as(upper, tip, [width, 0.018], glint, 6, Surface::Crystal);
    }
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
                if crown == super::super::Crown::Evergreen {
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
