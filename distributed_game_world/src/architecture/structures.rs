//! Shared components for temples, settlements, and ruined thresholds.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

mod buildings;
pub use buildings::{BuildingStyle, RoofForm};

#[derive(Clone, Copy)]
struct Frame {
    origin: Point,
    angle: f32,
}

impl Frame {
    fn point(self, p: Point) -> Point {
        let (s, c) = self.angle.sin_cos();
        add(
            self.origin,
            [c * p[0] - s * p[2], p[1], s * p[0] + c * p[2]],
        )
    }

    fn turn(self, angle: f32) -> Self {
        Self {
            angle: self.angle + angle,
            ..self
        }
    }

    fn square(self, half: f32, y: f32, lift: f32) -> [Point; 12] {
        [
            [1., 1.],
            [0.33, 1.],
            [-0.33, 1.],
            [-1., 1.],
            [-1., 0.33],
            [-1., -0.33],
            [-1., -1.],
            [-0.33, -1.],
            [0.33, -1.],
            [1., -1.],
            [1., -0.33],
            [1., 0.33],
        ]
        .map(|[x, z]| self.point([x * half, y + lift * (x * z).abs().powi(2), z * half]))
    }

    fn block(self, mesh: &mut Mesh, center: Point, size: Point, color: Color) {
        self.block_as(mesh, center, size, color, Surface::Masonry);
    }

    fn block_as(self, mesh: &mut Mesh, center: Point, size: Point, color: Color, surface: Surface) {
        let ring = |y| {
            [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]]
                .map(|[x, z]| self.point(add(center, [x * size[0] / 2., y, z * size[2] / 2.])))
        };
        let lo = ring(0.);
        let hi = ring(size[1]);
        mesh.join_as(&lo, &hi, color, surface);
        mesh.top_as(&hi, tint(color, 1.12), surface);
    }
}

fn roof_color(region: Region) -> Color {
    match region {
        Region::Highlands => [0.21, 0.36, 0.46],
        Region::Steppe => [0.63, 0.24, 0.12],
        Region::Forest => [0.13, 0.40, 0.29],
        Region::Meadow => [0.14, 0.43, 0.56],
    }
}

fn cloth_color(region: Region) -> Color {
    match region {
        Region::Highlands => [0.64, 0.26, 0.25],
        Region::Steppe => [0.14, 0.30, 0.51],
        Region::Forest => [0.64, 0.24, 0.13],
        Region::Meadow => [0.69, 0.23, 0.20],
    }
}

/// A suspended, folded cloth with small embroidered gold hem and cartouche.
/// The wave is baked into the sculpture, including the relief of the emblem.
fn banner(
    mesh: &mut Mesh,
    frame: Frame,
    [x, top, z]: Point,
    [width, height]: [f32; 2],
    color: Color,
) {
    let at = |u: f32, v: f32, relief: f32| {
        let fold = (u * 9.2).sin() * 0.045 * width + (v * 7. + u * 3.).sin() * v * 0.075 * width;
        frame.point([x + u * width, top - height * v, z + fold + relief])
    };
    frame.block_as(
        mesh,
        [x, top + 0.025, z],
        [width * 1.18, 0.055, 0.055],
        GOLD,
        Surface::Metal,
    );
    for j in 0..5 {
        let t0 = j as f32 / 5.;
        let t1 = (j + 1) as f32 / 5.;
        for i in 0..4 {
            let u0 = -0.5 + i as f32 * 0.25;
            let u1 = u0 + 0.25;
            let hem = if j == 4 {
                0.08 * (1. - (u0 + u1).abs())
            } else {
                0.
            };
            mesh.face_as(
                &[
                    at(u0, t0, 0.),
                    at(u0, t1 + hem, 0.),
                    at(u1, t1 + hem, 0.),
                    at(u1, t0, 0.),
                ],
                tint(color, if i % 2 == 0 { 0.86 } else { 1.10 }),
                Surface::Fabric,
            );
        }
    }
    for side in [-1., 1.] {
        mesh.face_as(
            &[
                at(side * 0.47, 0., 0.004),
                at(side * 0.47, 1., 0.004),
                at(side * 0.39, 1., 0.004),
                at(side * 0.39, 0., 0.004),
            ],
            GOLD,
            Surface::Fabric,
        );
    }
    mesh.face_as(
        &[
            at(-0.25, 0.47, 0.008),
            at(0., 0.20, 0.008),
            at(0.25, 0.47, 0.008),
            at(0., 0.73, 0.008),
        ],
        GOLD,
        Surface::Fabric,
    );
    mesh.face_as(
        &[
            at(-0.12, 0.47, 0.012),
            at(0., 0.35, 0.012),
            at(0.12, 0.47, 0.012),
            at(0., 0.59, 0.012),
        ],
        tint(color, 0.6),
        Surface::Fabric,
    );
}

/// A trail of ivy on a facade, with alternating folded leaves. The stems
/// conform to the stone plane while the leaf ridge catches the light.
fn ivy(mesh: &mut Mesh, frame: Frame, root: Point, length: f32, color: Color, rng: &mut Random) {
    let count = (length / 0.13).ceil().max(1.) as usize;
    let mut previous = frame.point(root);
    for i in 0..=count {
        let t = i as f32 / count as f32;
        let x = root[0] + (t * 8.).sin() * 0.085;
        let y = root[1] - t * length;
        let z = root[2] + 0.016 * (t * 11.).sin();
        let point = frame.point([x, y, z]);
        if i > 0 {
            mesh.limb_as(
                previous,
                point,
                [0.012, 0.008],
                tint(color, 0.48),
                4,
                Surface::Timber,
            );
        }
        previous = point;
        let side = if i % 2 == 0 { -1. } else { 1. };
        let size = rng.range(0.095, 0.16);
        let leaf = frame.point([x + side * size, y - size * 0.68, z + 0.035]);
        let ridge = frame.point([x + side * size * 0.48, y - size * 0.22, z + 0.067]);
        let upper = frame.point([x + side * size * 0.75, y + size * 0.27, z + 0.018]);
        let lower = frame.point([x + side * size * 0.20, y - size * 0.59, z + 0.012]);
        mesh.face_as(
            &[point, upper, leaf, ridge],
            tint(color, rng.range(0.79, 1.12)),
            Surface::Foliage,
        );
        mesh.face_as(
            &[point, ridge, leaf, lower],
            tint(color, 0.66),
            Surface::Foliage,
        );
    }
}

fn lantern(mesh: &mut Mesh, origin: Point, scale: f32) {
    mesh.lathe_tagged(
        origin,
        &[
            (0., scale * 0.035, GOLD, Surface::Metal),
            (0.045, scale * 0.12, BRONZE, Surface::Metal),
            (0.08, scale * 0.16, GOLD, Surface::Metal),
            (0.10, scale * 0.14, GOLD, Surface::Metal),
            (0.26, scale * 0.14, [0.93, 0.76, 0.32], Surface::Crystal),
            (0.285, scale * 0.17, GOLD, Surface::Metal),
            (0.35, scale * 0.095, BRONZE, Surface::Metal),
            (0.40, scale * 0.025, GOLD, Surface::Metal),
        ],
        6,
        0.,
        0.,
    );
    for j in 0..6 {
        let (s, c) = (TAU * j as f32 / 6.).sin_cos();
        mesh.limb_as(
            add(origin, [c * scale * 0.141, 0.10, s * scale * 0.141]),
            add(origin, [c * scale * 0.141, 0.26, s * scale * 0.141]),
            [0.009, 0.009],
            BRONZE,
            4,
            Surface::Metal,
        );
    }
    mesh.limb_as(
        add(origin, [0., 0.4, 0.]),
        add(origin, [0., 0.55, 0.]),
        [0.012, 0.012],
        BRONZE,
        5,
        Surface::Metal,
    );
}

/// A stepped podium with a carved cornice. Its base occupies the site's
/// original collision circle even when the tower narrows higher up.
fn podium(mesh: &mut Mesh, origin: Point, radius: f32, stone: Color) {
    mesh.lathe_tagged(
        origin,
        &[
            (-0.04, radius * 0.98, stone, Surface::Masonry),
            (0.14, radius * 0.98, tint(stone, 0.64), Surface::Masonry),
            (0.20, radius * 0.92, stone, Surface::Masonry),
            (0.36, radius * 0.92, stone, Surface::Masonry),
            (0.40, radius * 0.88, GOLD, Surface::Metal),
            (0.47, radius * 0.84, tint(stone, 1.08), Surface::Masonry),
        ],
        16,
        0.,
        0.,
    );
}

fn arched_panel(
    mesh: &mut Mesh,
    frame: Frame,
    [center, y, z]: Point,
    [width, height]: [f32; 2],
    stone: Color,
    door: bool,
) {
    let profile = |w: f32, h: f32, base: f32, depth: f32| {
        [
            frame.point([center - w, base, depth]),
            frame.point([center + w, base, depth]),
            frame.point([center + w, base + h * 0.68, depth]),
            frame.point([center + w * 0.71, base + h * 0.89, depth]),
            frame.point([center, base + h, depth]),
            frame.point([center - w * 0.71, base + h * 0.89, depth]),
            frame.point([center - w, base + h * 0.68, depth]),
        ]
    };
    mesh.face(
        &profile(width * 0.54, height + 0.065, y - 0.025, z),
        tint(stone, 1.15),
    );
    mesh.face_as(
        &profile(width * 0.42, height - 0.025, y, z + 0.006),
        if door { [0.10, 0.145, 0.13] } else { DEEP_TEAL },
        if door { Surface::Timber } else { Surface::Roof },
    );
    let at = |x, y| frame.point([center + x, y, z + 0.011]);
    if door {
        for i in [-1., 1.] {
            mesh.face_as(
                &[
                    at(i * width * 0.15 - 0.018, y + 0.025),
                    at(i * width * 0.15 + 0.018, y + 0.025),
                    at(i * width * 0.15 + 0.018, y + height * 0.79),
                    at(i * width * 0.15 - 0.018, y + height * 0.79),
                ],
                tint(BARK, 1.04),
                Surface::Timber,
            );
        }
        mesh.face_as(
            &[
                at(-width * 0.045, y + height * 0.41),
                at(width * 0.045, y + height * 0.41),
                at(width * 0.045, y + height * 0.49),
                at(-width * 0.045, y + height * 0.49),
            ],
            GOLD,
            Surface::Metal,
        );
    } else {
        let [bar_bottom, bar_top] = [0.47, 0.52].map(|fraction| y + height * fraction);
        mesh.face_as(
            &[
                at(-width * 0.35, bar_bottom),
                at(width * 0.35, bar_bottom),
                at(width * 0.35, bar_top),
                at(-width * 0.35, bar_top),
            ],
            GOLD,
            Surface::Metal,
        );
        for [bottom, top] in [[y + 0.03, bar_bottom], [bar_top, y + height * 0.85]] {
            mesh.face_as(
                &[
                    at(-width * 0.025, bottom),
                    at(width * 0.025, bottom),
                    at(width * 0.025, top),
                    at(-width * 0.025, top),
                ],
                GOLD,
                Surface::Metal,
            );
        }
    }
}

/// Timber-framed or stone wall stage. Each facade has true corner posts,
/// recessed arched doors or windows, and a carved sill below the roof.
fn storey(
    mesh: &mut Mesh,
    frame: Frame,
    half: f32,
    [base, height]: [f32; 2],
    region: Region,
    stone: Color,
    ground: bool,
) {
    let (timber, post_surface) = if matches!(region, Region::Forest | Region::Meadow) {
        (tint(BARK, 0.63), Surface::Timber)
    } else {
        (tint(stone, 0.67), Surface::Masonry)
    };
    let wall = if region == Region::Forest {
        blend(stone, BARK, 0.23)
    } else {
        stone
    };
    frame.block(mesh, [0., base, 0.], [half * 2., height, half * 2.], wall);
    let post = (half * 0.20).clamp(0.08, 0.24);
    let band_height = 0.075;
    let sill_top = base + band_height;
    let head_base = base + height - 0.13;
    for sx in [-1., 1.] {
        for sz in [-1., 1.] {
            frame.block_as(
                mesh,
                [sx * (half - post * 0.2), sill_top, sz * (half - post * 0.2)],
                [post, head_base - sill_top, post],
                timber,
                post_surface,
            );
        }
    }
    frame.block(
        mesh,
        [0., base, 0.],
        [half * 2.12, band_height, half * 2.12],
        tint(stone, 0.75),
    );
    frame.block_as(
        mesh,
        [0., head_base, 0.],
        [half * 2.12, band_height, half * 2.12],
        timber,
        post_surface,
    );
    frame.block_as(
        mesh,
        [0., base + height - 0.055, 0.],
        [half * 2.16, 0.055, half * 2.16],
        GOLD,
        Surface::Metal,
    );
    for side in 0..4 {
        let f = frame.turn(side as f32 * FRAC_PI_2);
        let door = ground && side == 0;
        arched_panel(
            mesh,
            f,
            [
                0.,
                base + if door { 0.10 } else { height * 0.24 },
                half + 0.006,
            ],
            [
                half * if door { 0.93 } else { 0.86 },
                height * if door { 0.77 } else { 0.52 },
            ],
            wall,
            door,
        );
        for sign in [-1., 1.] {
            let x = sign * half * 0.73;
            let z = half + 0.009;
            mesh.face_as(
                &[
                    f.point([x - 0.045, base + height * 0.18, z]),
                    f.point([x + 0.045, base + height * 0.18, z]),
                    f.point([x + 0.065, base + height * 0.71, z]),
                    f.point([x - 0.065, base + height * 0.71, z]),
                ],
                timber,
                post_surface,
            );
        }
    }
}

/// Broad curved roof with turned corners, a dark soffit and bright eaves.
/// The repeated face groups suggest ceramic tiles while keeping the triangle
/// count low enough for long views across many rooms.
fn roof(
    mesh: &mut Mesh,
    frame: Frame,
    y: f32,
    width: f32,
    rise: f32,
    region: Region,
    steep: bool,
) -> f32 {
    let color = roof_color(region);
    let sweep = width * if steep { 0.045 } else { 0.13 };
    let profile = [
        (
            y - 0.10,
            width * 0.71,
            0.,
            tint(BARK, 0.53),
            Surface::Timber,
        ),
        (
            y - 0.015,
            width * 1.05,
            sweep,
            tint(color, 0.48),
            Surface::Timber,
        ),
        (y + 0.05, width * 1.07, sweep, GOLD, Surface::Metal),
        (
            y + 0.105,
            width * 1.02,
            sweep,
            tint(color, 1.16),
            Surface::Roof,
        ),
        (
            y + rise * 0.32,
            width * 0.74,
            sweep * 0.44,
            color,
            Surface::Roof,
        ),
        (
            y + rise * 0.71,
            width * 0.42,
            sweep * 0.10,
            tint(color, 0.93),
            Surface::Roof,
        ),
        (y + rise, width * 0.18, 0., tint(color, 1.06), Surface::Roof),
        (y + rise + 0.055, width * 0.16, 0., GOLD, Surface::Metal),
    ];
    let mut lower = frame.square(profile[0].1, profile[0].0, profile[0].2);
    for &(h, r, corner, tone, surface) in &profile[1..] {
        let upper = frame.square(r, h, corner);
        for i in 0..lower.len() {
            let j = (i + 1) % lower.len();
            let c = tint(tone, if i % 3 == 1 { 0.95 } else { 1.07 });
            mesh.face_as(&[lower[i], upper[i], upper[j], lower[j]], c, surface);
        }
        lower = upper;
    }
    mesh.top_as(&lower, GOLD, Surface::Metal);
    // Upturned gilded roof-tip finials and individual exposed rafter ends.
    for corner in 0..4 {
        let f = frame.turn(corner as f32 * FRAC_PI_2);
        mesh.limb_as(
            f.point([width, y + sweep + 0.07, width]),
            f.point([width * 1.035, y + sweep + 0.16, width * 1.035]),
            [0.047, 0.018],
            GOLD,
            5,
            Surface::Metal,
        );
        for k in [-1., 0., 1.] {
            let x = k * width * 0.45;
            f.block_as(
                mesh,
                [x, y - 0.095, width * 0.89],
                [0.08, 0.09, width * 0.20],
                tint(BARK, 0.70),
                Surface::Timber,
            );
        }
    }
    y + rise + 0.055
}

fn sun_finial(mesh: &mut Mesh, frame: Frame, base: f32, radius: f32) {
    let center = base + radius * 1.48;
    mesh.lathe_as(
        frame.origin,
        &[
            (base - radius * 0.3, radius * 0.24, BRONZE),
            (base + radius * 0.62, radius * 0.21, GOLD),
            (center, radius * 0.17, GOLD),
        ],
        8,
        frame.angle,
        0.,
        Surface::Metal,
    );
    for side in 0..2 {
        let f = frame.turn(side as f32 * FRAC_PI_2);
        let at = |angle: f32, r: f32| f.point([angle.cos() * r, center + angle.sin() * r, 0.]);
        for i in 0..12 {
            let a = TAU * i as f32 / 12.;
            let b = a + TAU / 12.;
            mesh.face_as(
                &[
                    at(a, radius * 0.55),
                    at(a + TAU / 24., radius),
                    at(b, radius * 0.55),
                ],
                GOLD,
                Surface::Metal,
            );
            mesh.face_as(
                &[
                    f.point([0., center, 0.014]),
                    at(a, radius * 0.55),
                    at(b, radius * 0.55),
                ],
                tint(GOLD, 1.1),
                Surface::Metal,
            );
        }
    }
}

pub(super) fn temple(
    mesh: &mut Mesh,
    origin: Point,
    radius: f32,
    region: Region,
    recipe: Recipe,
    rng: &mut Random,
    facing: Option<f32>,
) {
    let palette = Palette::for_region(region);
    let angle = facing.unwrap_or_else(|| (rng.sample() * 4.).floor() * FRAC_PI_2 + PI / 16.);
    let frame = Frame { origin, angle };
    let stone = tint(palette.stone, rng.range(0.88, 1.08));
    podium(mesh, origin, radius, stone);
    let large = recipe != Recipe::Pavilion;
    let half = radius * 0.63;
    let tall = recipe == Recipe::Watchtower;
    let base_height = if tall { 2.20 } else { 1.81 };
    storey(mesh, frame, half, [0.47, base_height], region, stone, true);
    let eave = 0.47 + base_height + 0.07;
    if matches!(recipe, Recipe::Pagoda | Recipe::Pavilion) {
        let width = half * 1.40;
        let mut y = roof(
            mesh,
            frame,
            eave,
            width,
            0.53 + radius * 0.16,
            region,
            false,
        );
        if large {
            let second = half * 0.72;
            storey(mesh, frame, second, [y - 0.13, 0.94], region, stone, false);
            y = roof(
                mesh,
                frame,
                y + 0.81,
                second * 1.43,
                0.61 + radius * 0.08,
                region,
                false,
            );
            let third = second * 0.68;
            storey(mesh, frame, third, [y - 0.14, 0.60], region, stone, false);
            y = roof(mesh, frame, y + 0.46, third * 1.55, 0.63, region, false);
        }
        sun_finial(mesh, frame, y, if large { 0.27 } else { 0.20 });
    } else if tall {
        // Stone watchtower with a narrow lantern chamber and steep slate peak.
        frame.block(
            mesh,
            [0., eave - 0.18, 0.],
            [half * 2.20, 0.17, half * 2.20],
            tint(stone, 1.13),
        );
        let upper = half * 0.78;
        storey(
            mesh,
            frame,
            upper,
            [eave - 0.02, 1.31],
            region,
            stone,
            false,
        );
        let y = roof(
            mesh,
            frame,
            eave + 1.31,
            upper * 1.42,
            1.26 + radius * 0.16,
            region,
            true,
        );
        sun_finial(mesh, frame, y, 0.26);
    } else {
        // Steppe sun temples have a copper dome segmented into scalloped ribs.
        let width = half * 1.23;
        frame.block(
            mesh,
            [0., eave - 0.17, 0.],
            [width * 2., 0.17, width * 2.],
            stone,
        );
        let drum = half * 0.84;
        mesh.lathe_tagged(
            origin,
            &[
                (eave, drum, stone, Surface::Masonry),
                (eave + 0.1, drum, GOLD, Surface::Metal),
                (eave + 0.64, drum, stone, Surface::Masonry),
                (eave + 0.70, drum * 1.10, GOLD, Surface::Metal),
            ],
            16,
            angle,
            0.,
        );
        let y = eave + 0.70;
        let color = roof_color(region);
        mesh.lathe_tagged(
            origin,
            &[
                (y, drum * 1.18, BRONZE, Surface::Metal),
                (y + 0.11, drum * 1.24, GOLD, Surface::Metal),
                (y + 0.31, drum * 1.13, color, Surface::Roof),
                (y + 0.76, drum * 0.78, tint(color, 1.1), Surface::Roof),
                (y + 1.12, drum * 0.34, tint(color, 1.16), Surface::Roof),
                (y + 1.25, drum * 0.17, GOLD, Surface::Metal),
            ],
            20,
            angle,
            0.10,
        );
        sun_finial(mesh, frame, y + 1.25, 0.34);
    }
    // A pair of quartered standards gives the settlement silhouette motion
    // cues without adding an obstacle or a separate draw call.
    for side in [1, 3] {
        let f = frame.turn(side as f32 * FRAC_PI_2);
        banner(
            mesh,
            f,
            [0., eave - 0.06, half + 0.035],
            [(half * 0.77).min(0.70), if large { 1.04 } else { 0.71 }],
            cloth_color(region),
        );
        let lamp = f.point([half * 0.70, eave - 0.53, half * 1.08]);
        lantern(mesh, lamp, (radius * 0.65).clamp(0.60, 1.05));
    }
    if matches!(region, Region::Meadow | Region::Forest) {
        for side in [0, 2] {
            let f = frame.turn(side as f32 * FRAC_PI_2);
            ivy(
                mesh,
                f,
                [half * 0.68, eave - 0.08, half + 0.055],
                rng.range(0.70, 1.46),
                palette.moss,
                rng,
            );
        }
    }
}

pub(super) fn civil(
    mesh: &mut Mesh,
    origin: Point,
    radius: f32,
    region: Region,
    recipe: Recipe,
    rng: &mut Random,
    facing: Option<f32>,
) {
    let frame = Frame {
        origin,
        angle: facing.unwrap_or_else(|| rng.range(0., TAU)),
    };
    if recipe == Recipe::Colonnade {
        buildings::colonnade(mesh, frame, radius, region, rng);
    } else {
        buildings::civil_building(mesh, frame, radius, region, recipe, rng);
    }
}

/// Extruded voussoirs follow an arch curve. The ornamental arch can be intact
/// or missing its central stones, with surviving halves attached to jambs.
fn arch(
    mesh: &mut Mesh,
    frame: Frame,
    spring: f32,
    [inner, outer]: [f32; 2],
    depth: f32,
    stone: Color,
    broken: bool,
) {
    let count = 15;
    for i in 0..count {
        if broken && (5..=9).contains(&i) {
            continue;
        }
        let a = PI * i as f32 / count as f32 + 0.007;
        let b = PI * (i + 1) as f32 / count as f32 - 0.007;
        let at = |r: f32, theta: f32, z: f32| {
            frame.point([r * theta.cos(), spring + r * theta.sin(), z])
        };
        let front = [
            at(inner, a, depth / 2.),
            at(outer, a, depth / 2.),
            at(outer, b, depth / 2.),
            at(inner, b, depth / 2.),
        ];
        let back = [
            at(inner, a, -depth / 2.),
            at(outer, a, -depth / 2.),
            at(outer, b, -depth / 2.),
            at(inner, b, -depth / 2.),
        ];
        let color = if i == count / 2 {
            tint(stone, 1.18)
        } else {
            tint(stone, 0.83 + (i % 4) as f32 * 0.08)
        };
        mesh.face(&front, color);
        mesh.face(&[back[3], back[2], back[1], back[0]], color);
        for k in 0..4 {
            let j = (k + 1) % 4;
            mesh.face(
                &[front[k], back[k], back[j], front[j]],
                tint(color, if k == 1 { 1.1 } else { 0.76 }),
            );
        }
        // A narrow inset strip follows the inner lip of each carved block.
        for side in [-1., 1.] {
            let z = side * (depth * 0.5 + 0.002);
            let middle = inner + (outer - inner) * 0.16;
            mesh.face_as(
                &[
                    at(inner, a, z),
                    at(middle, a, z),
                    at(middle, b, z),
                    at(inner, b, z),
                ],
                if i % 3 == 1 { TEAL } else { GOLD },
                if i % 3 == 1 {
                    Surface::Roof
                } else {
                    Surface::Metal
                },
            );
        }
    }
}

pub(super) fn ruin(
    mesh: &mut Mesh,
    origin: Point,
    radius: f32,
    palette: &Palette,
    rng: &mut Random,
) {
    let frame = Frame {
        origin,
        angle: rng.range(0., TAU),
    };
    podium(mesh, origin, radius, palette.stone);
    let stone = palette.stone;
    let spring = 2.14;
    let inner = radius * 0.48;
    let outer = radius * 0.83;
    let depth = radius * 0.60;
    frame.block(
        mesh,
        [0., 0.45, 0.],
        [radius * 1.37, 1.02, radius * 0.90],
        tint(stone, 0.78),
    );
    for side in [-1., 1.] {
        let x = side * (inner + outer) * 0.5;
        let width = outer - inner;
        let n = 5;
        for i in 0..n {
            let y = 0.46 + (spring - 0.46) * i as f32 / n as f32;
            frame.block(
                mesh,
                [x, y, 0.],
                [width, (spring - 0.46) / n as f32 - 0.014, depth],
                tint(stone, rng.range(0.78, 1.08)),
            );
        }
        frame.block_as(
            mesh,
            [x, spring - 0.13, 0.],
            [width * 1.10, 0.07, depth * 1.06],
            GOLD,
            Surface::Metal,
        );
    }
    arch(mesh, frame, spring, [inner, outer], depth, stone, true);
    for side in [-1., 1.] {
        let f = frame.turn(if side > 0. { 0. } else { PI });
        banner(
            mesh,
            f,
            [inner * 0.55, 1.44, depth * 0.76],
            [radius * 0.30, 0.55],
            tint(palette.moss, 0.65),
        );
        ivy(
            mesh,
            f,
            [
                (inner + outer) * 0.5,
                spring + inner * 0.22,
                depth * 0.5 + 0.025,
            ],
            1.18,
            palette.moss,
            rng,
        );
    }
}

/// Monumental gate over an existing opening. Pillars sit to either side of
/// the clear span and the arch begins at 3.9 m, preserving ordinary movement
/// below it. Each caller can generate its half of a shared wall's thickness.
/// `angle` is the heading of the opening's horizontal axis.
pub fn gateway(
    mesh: &mut Mesh,
    origin: Point,
    angle: f32,
    half_opening: f32,
    depth: f32,
    region: Region,
) {
    let frame = Frame { origin, angle };
    let stone = Palette::for_region(region).stone;
    let inner = half_opening;
    let outer = inner + 0.53;
    let spring = 3.9;
    for side in [-1., 1.] {
        let x = side * (inner + outer) / 2.;
        let width = outer - inner;
        frame.block_as(
            mesh,
            [x, 1.49, 0.],
            [width, 0.17, depth],
            GOLD,
            Surface::Metal,
        );
        for i in 0..7 {
            frame.block(
                mesh,
                [x, 1.66 + i as f32 * 0.31, 0.],
                [width - 0.015, 0.294, depth - 0.008],
                tint(stone, 0.87 + (i % 3) as f32 * 0.075),
            );
        }
        frame.block_as(
            mesh,
            [x, 3.83, 0.],
            [width, 0.07, depth],
            TEAL,
            Surface::Roof,
        );
    }
    arch(mesh, frame, spring, [inner, outer], depth, stone, false);
    // A tiny gilt crown marks the peak without further widening the gate.
    let y = spring + outer;
    for sign in [-1., 1.] {
        let z = sign * (depth * 0.5 - 0.001);
        mesh.face_as(
            &[
                frame.point([-0.17, y - 0.16, z]),
                frame.point([0., y + 0.20, z]),
                frame.point([0.17, y - 0.16, z]),
                frame.point([0., y - 0.34, z]),
            ],
            GOLD,
            Surface::Metal,
        );
    }
}

/// The ring of a portal: two stacks of heavy blocks and a round top, clear
/// for `half_opening` to both sides and up to `spring` before it curves in.
pub fn portal_ring(mesh: &mut Mesh, origin: Point, half_opening: f32, spring: f32, region: Region) {
    let frame = Frame { origin, angle: 0. };
    let stone = tint(Palette::for_region(region).stone, 0.82);
    let (inner, outer) = (half_opening, half_opening + 0.82);
    let (middle, width) = ((inner + outer) / 2., outer - inner);
    const COURSES: usize = 5;
    let foot = 0.34;
    let course = (spring - foot) / COURSES as f32;
    for side in [-1., 1.] {
        // The footing reaches into sloping ground.
        frame.block(
            mesh,
            [side * (middle + 0.08), -0.6, 0.],
            [width + 0.16, foot + 0.6, 1.06],
            tint(stone, 0.8),
        );
        for i in 0..COURSES {
            let odd = i % 2 == 1;
            frame.block(
                mesh,
                [side * middle, foot + i as f32 * course, 0.],
                [
                    width - if odd { 0.05 } else { 0. },
                    course - 0.016,
                    if odd { 0.78 } else { 0.84 },
                ],
                tint(stone, if odd { 1.08 } else { 0.94 }),
            );
        }
    }
    arch(mesh, frame, spring, [inner, outer], 0.84, stone, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_ring_leaves_its_opening_clear() {
        let mut mesh = Mesh::default();
        portal_ring(&mut mesh, [0.; 3], 1.7, 2.2, Region::Meadow);
        for [x, y, _] in mesh.positions.as_chunks::<3>().0 {
            let r = if *y > 2.2 { x.hypot(y - 2.2) } else { x.abs() };
            assert!(r >= 1.7 - 1e-3, "{x} {y}");
        }
    }

    #[test]
    fn temple_storey_facade_trims_meet_without_overlapping() {
        let mut mesh = Mesh::default();
        storey(
            &mut mesh,
            Frame {
                origin: [0.; 3],
                angle: 0.,
            },
            1.,
            [0., 1.],
            Region::Forest,
            Palette::for_region(Region::Forest).stone,
            false,
        );
        let positions = mesh.positions.as_chunks::<3>().0;
        for probe in [
            [0.98, 0.04, 1.06],
            [0.98, 0.91, 1.06],
            [0.009, 0.495, 1.017],
        ] {
            let coverage = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| tri.map(|i| positions[i as usize]))
                .filter(|tri| tri.iter().all(|p| (p[2] - probe[2]).abs() < 1e-5))
                .filter(|tri| {
                    let side = |i| {
                        let [x, y, _] = tri[i];
                        let [u, v, _] = tri[(i + 1) % 3];
                        (u - x) * (probe[1] - y) - (v - y) * (probe[0] - x)
                    };
                    let sides = [side(0), side(1), side(2)];
                    sides.iter().all(|&s| s > 0.) || sides.iter().all(|&s| s < 0.)
                })
                .count();
            assert_eq!(coverage, 1, "facade layers at {probe:?}");
        }
    }
}
