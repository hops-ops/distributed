//! Adaptable, collision-sized civil architecture. The frontage and ornament
//! are independent of the footprint supplied by the simulation.
use super::*;

/// Silhouette of a civic or residential building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofForm {
    Gabled,
    Hipped,
    Terraced,
    Dome,
    Spire,
}

/// A facade recipe suitable for both procedural and externally authored
/// buildings. Frontage is the width/depth ratio, height is total wall
/// height in metres, and window_bays is the number of windows per storey
/// along the front. The assigned collision radius constrains the entire
/// low structure independently of these visual parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildingStyle {
    pub height: f32,
    pub storeys: u8,
    pub frontage: f32,
    pub window_bays: u8,
    pub roof: RoofForm,
    /// Visible roof rise divided by wall height.
    pub roof_rise: f32,
    /// Engaged columns or pilasters along the street facade.
    pub columns: u8,
    pub wall: Color,
    pub roof_color: Color,
    pub trim: Color,
    pub window_color: Color,
}

impl BuildingStyle {
    /// Materials and roof silhouettes follow local climate and craft.
    pub fn regional(region: Region, radius: f32, rng: &mut Random) -> Self {
        let stone = Palette::for_region(region).stone;
        let (roof, wall, trim) = match region {
            Region::Highlands => (RoofForm::Gabled, tint(stone, 0.92), [0.36, 0.28, 0.22]),
            Region::Steppe => (
                if rng.sample() > 0.72 {
                    RoofForm::Dome
                } else {
                    RoofForm::Terraced
                },
                blend(stone, [0.96, 0.81, 0.64], 0.32),
                [0.55, 0.26, 0.10],
            ),
            Region::Forest => (
                RoofForm::Hipped,
                blend(stone, [0.67, 0.45, 0.26], 0.35),
                [0.30, 0.19, 0.11],
            ),
            Region::Meadow => (
                if rng.sample() > 0.52 {
                    RoofForm::Gabled
                } else {
                    RoofForm::Hipped
                },
                blend(stone, [0.92, 0.86, 0.65], 0.24),
                [0.27, 0.36, 0.32],
            ),
        };
        let storeys = if radius >= 2.2 { 2 } else { 1 };
        let height = (radius * 1.40).clamp(1.72, 2.85) * storeys as f32 * rng.range(0.92, 1.08);
        let roof_rise = match roof {
            RoofForm::Gabled => (radius * 0.55 / height).clamp(0.20, 0.52),
            RoofForm::Hipped => (radius * 0.36 / height).clamp(0.17, 0.45),
            RoofForm::Dome => (radius * 0.36 / height).clamp(0.18, 0.45),
            RoofForm::Terraced => 0.10,
            RoofForm::Spire => 0.80,
        };
        Self {
            height,
            storeys,
            frontage: rng.range(1.12, 1.65),
            window_bays: (radius * 1.4).round().clamp(1., 4.) as u8,
            roof,
            roof_rise,
            columns: if radius >= 2.3 { 3 } else { 0 },
            wall: tint(wall, rng.range(0.88, 1.08)),
            roof_color: tint(roof_color(region), rng.range(0.88, 1.10)),
            trim,
            window_color: [0.98, 0.59, 0.17],
        }
    }

    fn bounded(self) -> Self {
        let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
        let pigment = |color: Color| color.map(|v| finite(v, 0.5).clamp(0., 1.));
        Self {
            height: finite(self.height, 2.4).clamp(1.45, 12.),
            storeys: self.storeys.clamp(1, 4),
            frontage: finite(self.frontage, 1.3).clamp(0.65, 2.4),
            window_bays: self.window_bays.clamp(1, 6),
            roof_rise: finite(self.roof_rise, 0.32).clamp(0.03, 1.50),
            columns: self.columns.min(6),
            wall: pigment(self.wall),
            roof_color: pigment(self.roof_color),
            trim: pigment(self.trim),
            window_color: pigment(self.window_color),
            ..self
        }
    }

    /// Wall height and completed storeys fitted to the reserved radius.
    /// A positive finite radius is required, as for `emit`.
    pub fn fitted_wall(self, radius: f32) -> Option<(f32, u8)> {
        if !radius.is_finite() || radius <= 0. {
            return None;
        }
        let height = self.height.clamp(1.50, radius * 2.5 + 2.);
        let floors = self.storeys.min((height / 1.45).floor() as u8).max(1);
        Some((height, floors))
    }

    /// Emit a furnished facade with its door facing the supplied rotation
    /// from the positive Z axis. Geometry is scaled to the reserved site.
    pub fn emit(self, mesh: &mut Mesh, origin: Point, radius: f32, facing: f32, seed: u32) {
        if !radius.is_finite() || radius <= 0. || !origin.iter().all(|p| p.is_finite()) {
            return;
        }
        let start = mesh.materials.len();
        let frame = Frame {
            origin,
            angle: if facing.is_finite() { facing } else { 0. },
        };
        residential(
            mesh,
            frame,
            radius,
            self.bounded(),
            Recipe::House,
            false,
            &mut Random::new(seed),
        );
        mesh.placements.push(Placement {
            vertices: start..mesh.materials.len(),
            center: [origin[0], origin[2]],
            radius,
            elevation: origin[1],
            crown: None,
        });
    }
}

fn panel(
    mesh: &mut Mesh,
    frame: Frame,
    [x, sill, z]: Point,
    [width, height]: [f32; 2],
    style: BuildingStyle,
    door: bool,
) {
    let half = width * 0.5;
    let at = |x: f32, y: f32, relief: f32| frame.point([x, y, z + relief]);
    // Recessed impression: carved lintel, sill and dark reveal surround
    // the bright inset glass. None of these exceed the reserved site.
    let rect = |mesh: &mut Mesh, [l, b, r, t]: [f32; 4], depth, color, surface| {
        mesh.face_as(
            &[
                at(l, b, depth),
                at(r, b, depth),
                at(r, t, depth),
                at(l, t, depth),
            ],
            color,
            surface,
        );
    };
    rect(
        mesh,
        [x - half, sill, x + half, sill + height],
        0.006,
        style.trim,
        Surface::Timber,
    );
    rect(
        mesh,
        [
            x - half * 0.86,
            sill + 0.025,
            x + half * 0.86,
            sill + height - 0.025,
        ],
        0.009,
        tint(style.trim, 0.32),
        Surface::Timber,
    );
    let pane = if door {
        tint(style.trim, 0.62)
    } else {
        style.window_color
    };
    let top = sill + height - 0.065;
    if door {
        rect(
            mesh,
            [x - half * 0.70, sill + 0.06, x + half * 0.70, top],
            0.012,
            pane,
            Surface::Timber,
        );
    } else {
        let middle = sill + height * 0.58;
        for (i, [l, b, r, t]) in [
            [x - half * 0.70, sill + 0.06, x, middle],
            [x, sill + 0.06, x + half * 0.70, middle],
            [x - half * 0.70, middle, x, top],
            [x, middle, x + half * 0.70, top],
        ]
        .into_iter()
        .enumerate()
        {
            rect(
                mesh,
                [l, b, r, t],
                0.012,
                tint(pane, [0.78, 0.96, 1.03, 0.88][i]),
                Surface::Crystal,
            );
        }
    }
    frame.block_as(
        mesh,
        [x, sill - 0.024, z + 0.006],
        [width * 1.13, 0.045, 0.045],
        tint(style.wall, 1.13),
        Surface::Masonry,
    );
    frame.block_as(
        mesh,
        [x, sill + height - 0.012, z + 0.006],
        [width * 1.18, 0.06, 0.044],
        style.trim,
        Surface::Timber,
    );
    if door {
        rect(
            mesh,
            [
                x + half * 0.34,
                sill + height * 0.53,
                x + half * 0.53,
                sill + height * 0.58,
            ],
            0.017,
            GOLD,
            Surface::Metal,
        );
    } else {
        let bar = (width * 0.043).clamp(0.009, 0.027);
        rect(
            mesh,
            [x - bar, sill + 0.06, x + bar, top],
            0.017,
            style.trim,
            Surface::Timber,
        );
        let middle = sill + height * 0.58;
        rect(
            mesh,
            [x - half * 0.70, middle - bar, x + half * 0.70, middle + bar],
            0.017,
            style.trim,
            Surface::Timber,
        );
    }
}

fn rectangular_roof(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    eave: f32,
    rise: f32,
    style: BuildingStyle,
) {
    let [x, z] = half.map(|v| v * 1.17);
    let corners = |x: f32, z: f32, y: f32| {
        [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]].map(|[u, v]| frame.point([u * x, y, v * z]))
    };
    let bottom = corners(x * 0.94, z * 0.94, eave - 0.08);
    let edge = corners(x, z, eave);
    mesh.join_as(&bottom, &edge, tint(style.trim, 0.70), Surface::Timber);
    let rim = corners(x, z, eave + 0.045);
    mesh.join_as(&edge, &rim, tint(style.roof_color, 1.22), Surface::Roof);
    let (ridge_x, ridge_z) = match style.roof {
        RoofForm::Gabled => (x * 0.95, z * 0.025),
        RoofForm::Spire => (x * 0.03, z * 0.03),
        _ => (x * 0.36, z * 0.18),
    };
    let crown = corners(ridge_x, ridge_z, eave + rise);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let gable = style.roof == RoofForm::Gabled && i % 2 == 1;
        mesh.face_as(
            &[rim[i], crown[i], crown[j], rim[j]],
            if gable {
                style.wall
            } else {
                tint(style.roof_color, 0.94 + i as f32 * 0.035)
            },
            if gable {
                Surface::Masonry
            } else {
                Surface::Roof
            },
        );
        if gable {
            // A diamond attic light lies on the gable's sloping plane.
            let f = frame.turn(i as f32 * FRAC_PI_2);
            let relief = add(f.point([0., 0., 0.012]), scaled(frame.origin, -1.));
            let at = |u: f32, t: f32| {
                let bottom = add(scaled(rim[i], 1. - u), scaled(rim[j], u));
                let top = add(scaled(crown[i], 1. - u), scaled(crown[j], u));
                add(add(scaled(bottom, 1. - t), scaled(top, t)), relief)
            };
            mesh.face_as(
                &[at(0.5, 0.18), at(0.29, 0.49), at(0.5, 0.77), at(0.71, 0.49)],
                style.trim,
                Surface::Timber,
            );
            mesh.face_as(
                &[at(0.5, 0.25), at(0.35, 0.49), at(0.5, 0.70), at(0.65, 0.49)]
                    .map(|p| add(p, scaled(relief, 0.4))),
                style.window_color,
                Surface::Crystal,
            );
        }
    }
    mesh.top_as(&crown, tint(style.roof_color, 1.20), Surface::Roof);
    // Raised standing seams along the slope, plus a contrasting ridge cap.
    for side in [-1., 1.] {
        for i in 0..7 {
            let t = (i as f32 / 6. - 0.5) * 1.86;
            mesh.limb_as(
                frame.point([x * t, eave + 0.052, side * z]),
                frame.point([ridge_x * t, eave + rise + 0.014, side * ridge_z]),
                [0.014, 0.012],
                tint(style.roof_color, 1.18),
                4,
                Surface::Roof,
            );
        }
    }
    mesh.limb_as(
        frame.point([-ridge_x, eave + rise + 0.025, 0.]),
        frame.point([ridge_x, eave + rise + 0.025, 0.]),
        [0.055, 0.055],
        tint(style.roof_color, 1.35),
        5,
        Surface::Roof,
    );
}

fn roof_for_style(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    eave: f32,
    style: BuildingStyle,
) -> f32 {
    let [x, z] = half;
    match style.roof {
        RoofForm::Gabled | RoofForm::Hipped | RoofForm::Spire => {
            let ceiling = if style.roof == RoofForm::Spire {
                (x + z) * 3.0
            } else {
                (x + z) * 1.30
            };
            let rise = (style.height * style.roof_rise).clamp(0.22, ceiling.max(0.22));
            rectangular_roof(mesh, frame, half, eave, rise, style);
            if style.roof == RoofForm::Spire {
                mesh.lathe_as(
                    frame.origin,
                    &[
                        (eave + rise, 0.045, GOLD),
                        (eave + rise + 0.22, 0.021, GOLD),
                        (eave + rise + 0.31, 0.004, GOLD),
                    ],
                    8,
                    frame.angle,
                    0.,
                    Surface::Metal,
                );
                eave + rise + 0.31
            } else {
                eave + rise
            }
        }
        RoofForm::Terraced | RoofForm::Dome => {
            frame.block_as(
                mesh,
                [0., eave - 0.045, 0.],
                [2.18 * x, 0.13, 2.18 * z],
                style.roof_color,
                Surface::Roof,
            );
            if style.roof == RoofForm::Dome {
                let r = z.min(x) * 0.90;
                let rise = (style.height * style.roof_rise).clamp(0.24, ((x + z) * 1.35).max(0.24));
                mesh.lathe_tagged(
                    frame.origin,
                    &[
                        (eave + 0.08, r, style.trim, Surface::Metal),
                        (eave + 0.18, r * 1.04, GOLD, Surface::Metal),
                        (eave + 0.28, r * 1.08, style.roof_color, Surface::Roof),
                        (
                            eave + 0.28 + rise * 0.54,
                            r * 0.81,
                            tint(style.roof_color, 1.10),
                            Surface::Roof,
                        ),
                        (
                            eave + 0.28 + rise * 0.94,
                            r * 0.35,
                            style.roof_color,
                            Surface::Roof,
                        ),
                        (eave + 0.28 + rise, r * 0.08, GOLD, Surface::Metal),
                    ],
                    16,
                    frame.angle,
                    0.07,
                );
                let top = eave + 0.28 + rise;
                mesh.lathe_as(
                    frame.origin,
                    &[
                        (top, r * 0.13, GOLD),
                        (top + 0.13, r * 0.06, GOLD),
                        (top + 0.19, 0.008, GOLD),
                    ],
                    8,
                    frame.angle,
                    0.,
                    Surface::Metal,
                );
                top + 0.19
            } else {
                frame.block(
                    mesh,
                    [0., eave + 0.05, 0.],
                    [x * 1.75, 0.07, z * 1.75],
                    style.wall,
                );
                for i in 0..4 {
                    let f = frame.turn(i as f32 * FRAC_PI_2);
                    let [w, d] = if i % 2 == 0 { [x, z] } else { [z, x] };
                    f.block(
                        mesh,
                        [0., eave + 0.065, d],
                        [2.08 * w, 0.28, 0.13],
                        style.wall,
                    );
                    for j in [-1., 0., 1.] {
                        f.block(
                            mesh,
                            [j * w * 0.83, eave + 0.345, d],
                            [w * 0.18, 0.12, 0.18],
                            style.wall,
                        );
                    }
                }
                eave + 0.465
            }
        }
    }
}

fn market_awning(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    radius: f32,
    eave: f32,
    style: BuildingStyle,
) {
    let [x, z] = half;
    let projection = radius * 0.32;
    let high = eave - 0.18;
    let low = high - 0.22;
    for j in 0..8 {
        let a = -x + 2. * x * j as f32 / 8.;
        let b = -x + 2. * x * (j + 1) as f32 / 8.;
        let c = if j % 2 == 0 {
            [0.72, 0.19, 0.10]
        } else {
            [0.94, 0.82, 0.51]
        };
        mesh.face_as(
            &[
                frame.point([a, high, z]),
                frame.point([a, low, z + projection]),
                frame.point([b, low, z + projection]),
                frame.point([b, high, z]),
            ],
            c,
            Surface::Fabric,
        );
        mesh.face_as(
            &[
                frame.point([a, low, z + projection]),
                frame.point([a, low - 0.13, z + projection]),
                frame.point([b, low - 0.13, z + projection]),
                frame.point([b, low, z + projection]),
            ],
            tint(c, 0.89),
            Surface::Fabric,
        );
    }
    // Counter and crates stay inside the stall's collision circle.
    frame.block_as(
        mesh,
        [0., 0.28, z + projection * 0.55],
        [x * 1.76, 0.37, projection * 0.64],
        tint(style.trim, 0.78),
        Surface::Timber,
    );
    frame.block_as(
        mesh,
        [0., 0.65, z + projection * 0.55],
        [x * 1.84, 0.075, projection * 0.75],
        tint(style.wall, 0.84),
        Surface::Timber,
    );
    for i in 0..3 {
        let r = projection * 0.22;
        let at = frame.point([x * (i as f32 - 1.) * 0.52, 0.725, z + projection * 0.55]);
        let pigment = [[0.75, 0.34, 0.12], [0.27, 0.53, 0.43], [0.93, 0.65, 0.23]][i];
        mesh.lathe_as(
            at,
            &[
                (0., r * 0.76, style.trim),
                (r * 0.44, r, pigment),
                (r * 0.90, r * 0.91, pigment),
                (r * 1.05, r * 0.85, GOLD),
            ],
            6,
            frame.angle,
            0.,
            Surface::Masonry,
        );
    }
    for sign in [-1., 1.] {
        let top = frame.point([sign * x * 0.95, low, z + projection]);
        let bottom = frame.point([sign * x * 0.95, 0.23, z + projection]);
        mesh.limb_as(bottom, top, [0.028, 0.028], style.trim, 5, Surface::Timber);
    }
}

/// Real shafts, plinths and capitals engage the front wall. Their centers
/// lie between the visible window bays, and their circular projection
/// remains inside the original collision circle.
/// A small site makes a trading stand with a broad canopy and wares on a
/// continuous counter. Its full-size supports still mark the collision circle.
fn market_stall(mesh: &mut Mesh, frame: Frame, radius: f32, region: Region, style: BuildingStyle) {
    let (x, z) = (radius * 0.70, radius * 0.54);
    let eave = 2.15;
    let peak = 2.47;
    let plinth = [
        (-0.22, radius * 0.96, tint(style.wall, 0.70)),
        (0.09, radius * 0.96, style.wall),
        (0.14, radius * 0.92, tint(style.wall, 1.08)),
    ];
    mesh.lathe(frame.origin, &plinth, 12, frame.angle, 0.);
    for u in [-1., 1.] {
        for v in [-1., 1.] {
            let foot = frame.point([u * x * 0.84, 0.14, v * z * 0.84]);
            let top = frame.point([u * x * 0.84, eave, v * z * 0.84]);
            mesh.limb_as(foot, top, [0.055, 0.045], style.trim, 6, Surface::Timber);
        }
    }
    for sign in [-1., 1.] {
        frame.block_as(
            mesh,
            [0., eave - 0.10, sign * z * 0.84],
            [x * 1.84, 0.10, 0.09],
            style.trim,
            Surface::Timber,
        );
    }
    let colors = [cloth_color(region), [0.92, 0.79, 0.52]];
    for j in 0..8 {
        let a = -x + 2. * x * j as f32 / 8.;
        let b = a + x * 0.25;
        let color = colors[j % 2];
        mesh.face_as(
            &[
                frame.point([a, peak, 0.]),
                frame.point([a, eave, z]),
                frame.point([b, eave, z]),
                frame.point([b, peak, 0.]),
            ],
            color,
            Surface::Fabric,
        );
        mesh.face_as(
            &[
                frame.point([b, peak, 0.]),
                frame.point([b, eave, -z]),
                frame.point([a, eave, -z]),
                frame.point([a, peak, 0.]),
            ],
            tint(color, 0.92),
            Surface::Fabric,
        );
        mesh.face_as(
            &[
                frame.point([a, eave, z]),
                frame.point([a, eave - 0.14, z]),
                frame.point([b, eave - 0.14, z]),
                frame.point([b, eave, z]),
            ],
            tint(color, 0.85),
            Surface::Fabric,
        );
    }
    // One continuous counter, a full-width lower cupboard and shelves at
    // the back occupy the stand, with small containers above them.
    frame.block_as(
        mesh,
        [0., 0.14, z * 0.10],
        [1.76 * x, 0.87, z * 1.15],
        tint(style.trim, 0.86),
        Surface::Timber,
    );
    frame.block_as(
        mesh,
        [0., 1.01, z * 0.10],
        [1.90 * x, 0.09, z * 1.30],
        tint(style.wall, 0.94),
        Surface::Timber,
    );
    frame.block_as(
        mesh,
        [0., 0.14, -z * 0.73],
        [1.76 * x, 1.26, z * 0.28],
        style.trim,
        Surface::Timber,
    );
    for i in 0..3 {
        let at = frame.point([x * (i as f32 - 1.) * 0.52, 1.10, z * 0.16]);
        let r = (radius * 0.12).clamp(0.07, 0.18);
        let pigment = [[0.77, 0.34, 0.13], [0.22, 0.49, 0.43], [0.89, 0.61, 0.22]][i];
        mesh.lathe(
            at,
            &[
                (0., r * 0.64, style.trim),
                (r * 0.35, r, pigment),
                (r * 1.1, r * 0.87, pigment),
                (r * 1.2, r * 0.91, GOLD),
            ],
            8,
            frame.angle,
            0.,
        );
    }
}

fn facade_columns(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    floor_height: f32,
    style: BuildingStyle,
) {
    if style.columns == 0 {
        return;
    }
    let [x, z] = half;
    let count = style.columns.min((2. * x / 0.23).round().max(1.) as u8);
    let radius = (x / (count as f32 * 5. + 2.)).clamp(0.023, 0.095);
    let height = (floor_height * 0.91).max(0.4);
    for i in 0..count {
        let u = if count == 1 {
            0.
        } else {
            ((i as f32 / (count - 1) as f32) * 2. - 1.) * x * 0.88
        };
        let p = frame.point([u, 0.25, z + radius * 0.28]);
        mesh.lathe_tagged(
            p,
            &[
                (0., radius * 1.30, tint(style.wall, 0.72), Surface::Masonry),
                (
                    0.075,
                    radius * 1.34,
                    tint(style.wall, 1.16),
                    Surface::Masonry,
                ),
                (0.13, radius * 1.08, GOLD, Surface::Metal),
                (0.20, radius, style.wall, Surface::Masonry),
                (
                    height - 0.18,
                    radius * 0.83,
                    tint(style.wall, 1.07),
                    Surface::Masonry,
                ),
                (height - 0.13, radius * 1.18, GOLD, Surface::Metal),
                (height - 0.05, radius * 1.30, style.wall, Surface::Masonry),
                (
                    height,
                    radius * 1.36,
                    tint(style.wall, 1.12),
                    Surface::Masonry,
                ),
            ],
            10,
            frame.angle,
            0.08,
        );
    }
    frame.block_as(
        mesh,
        [0., 0.25 + height, z + radius * 0.28],
        [2.03 * x, 0.07, radius * 2.30],
        tint(style.wall, 1.17),
        Surface::Masonry,
    );
}

fn residential(
    mesh: &mut Mesh,
    frame: Frame,
    radius: f32,
    style: BuildingStyle,
    recipe: Recipe,
    vernacular: bool,
    rng: &mut Random,
) {
    // Use an inscribed rectangle with room for projecting frame and sill.
    let scale = match recipe {
        Recipe::Market => 0.70,
        Recipe::House if vernacular => 0.85,
        _ => 0.88,
    };
    let extent = (radius - 0.08).max(radius * 0.65) * scale;
    let z = extent / (style.frontage * style.frontage + 1.).sqrt();
    let x = z * style.frontage;
    let half = [x, z];
    if vernacular && recipe == Recipe::House {
        mesh.lathe(
            frame.origin,
            &[
                (-0.34, radius * 0.98, tint(style.wall, 0.64)),
                (0.025, radius * 0.98, tint(style.wall, 0.79)),
                (0.09, radius * 0.96, tint(style.wall, 0.87)),
            ],
            16,
            frame.angle,
            0.,
        );
    }
    let footing = if vernacular {
        (radius * 0.48).max(0.34)
    } else {
        0.34
    };
    frame.block(
        mesh,
        [0., -footing, 0.],
        [2.12 * x, footing + 0.12, 2.12 * z],
        tint(style.wall, 0.67),
    );
    frame.block(
        mesh,
        [0., 0.10, 0.],
        [2.07 * x, 0.15, 2.07 * z],
        tint(style.wall, 1.10),
    );
    let y = 0.25;
    let (height, floors) = style
        .fitted_wall(radius)
        .expect("validated building radius");
    let floor_height = height / floors as f32;
    for floor in 0..floors {
        let base = y + floor as f32 * floor_height;
        frame.block(
            mesh,
            [0., base, 0.],
            [2. * x, floor_height, 2. * z],
            tint(style.wall, rng.range(0.96, 1.05)),
        );
        if floor > 0 || recipe == Recipe::Guildhall {
            frame.block_as(
                mesh,
                [0., base - 0.055, 0.],
                [2.10 * x, 0.095, 2.10 * z],
                tint(style.wall, 1.20),
                Surface::Masonry,
            );
            frame.block_as(
                mesh,
                [0., base + 0.04, 0.],
                [2.06 * x, 0.035, 2.06 * z],
                GOLD,
                Surface::Metal,
            );
        }
        for side in 0..4 {
            let f = frame.turn(side as f32 * FRAC_PI_2);
            let [width, depth] = if side % 2 == 0 { half } else { [z, x] };
            let edge = (width * 0.12).clamp(0.035, 0.13);
            f.block_as(
                mesh,
                [0., base + floor_height - 0.10, depth],
                [2. * width, 0.10, edge * 0.45],
                style.trim,
                Surface::Timber,
            );
            for s in [-1., 1.] {
                f.block_as(
                    mesh,
                    [s * (width - edge * 0.5), base, depth],
                    [edge, floor_height, edge * 0.66],
                    style.trim,
                    Surface::Timber,
                );
            }
            let desired = if side % 2 == 0 {
                style.window_bays
            } else {
                style.window_bays.saturating_sub(1).max(1)
            };
            // The observed frontage counts window bays. Imported designs
            // get a separate entrance bay on the ground floor rather than
            // losing one of those observed glazed openings.
            let slots = desired + u8::from(!vernacular && floor == 0 && side == 0);
            let n = slots.min((width * 2. / 0.32).floor().max(1.) as u8);
            let spacing = 1.65 * width / n as f32;
            if vernacular && recipe == Recipe::House && style.frontage > 1.40 {
                // Timber rails and short diagonal braces are visible even
                // when a compact cottage only accommodates one window bay.
                f.block_as(
                    mesh,
                    [0., base + floor_height * 0.27, depth],
                    [2. * width, edge * 0.58, edge * 0.48],
                    style.trim,
                    Surface::Timber,
                );
                for sign in [-1., 1.] {
                    let lower = f.point([
                        sign * width * 0.90,
                        base + floor_height * 0.27,
                        depth + 0.012,
                    ]);
                    let upper = f.point([
                        sign * width * 0.64,
                        base + floor_height * 0.40,
                        depth + 0.012,
                    ]);
                    mesh.limb_as(
                        lower,
                        upper,
                        [edge * 0.28, edge * 0.28],
                        style.trim,
                        4,
                        Surface::Timber,
                    );
                }
            }
            for j in 0..n {
                let u = spacing * (j as f32 + 0.5 - n as f32 * 0.5);
                let door = floor == 0 && side == 0 && j == n / 2;
                let sill = base + floor_height * if door { 0.04 } else { 0.34 };
                let window_height = floor_height * if door { 0.78 } else { 0.49 };
                panel(
                    mesh,
                    f,
                    [u, sill, depth],
                    [spacing * 0.78, window_height],
                    style,
                    door,
                );
            }
        }
    }
    if vernacular && matches!(recipe, Recipe::House | Recipe::Guildhall) {
        let bays = style.window_bays.min((2. * x / 0.32).floor().max(1.) as u8);
        let spacing = 1.65 * x / bays as f32;
        let door_x = if bays.is_multiple_of(2) {
            0.5 * spacing
        } else {
            0.
        };
        let width = spacing * 1.05;
        let end = ((radius * 0.94).powi(2) - (door_x.abs() + width * 0.5).powi(2))
            .max(z * z)
            .sqrt();
        let length = (end - z).max(0.02);
        // A stone landing spans the remaining part of the house's reserved
        // circle and meets the street at its approach. The upper step comes
        // up to the entrance sill without extending past the footprint.
        frame.block(
            mesh,
            [door_x, -0.10, z + length * 0.5],
            [width, 0.22, length],
            tint(style.wall, 0.82),
        );
        frame.block(
            mesh,
            [door_x, 0.12, z + length * 0.23],
            [width * 0.94, 0.13, length * 0.46],
            tint(style.wall, 1.04),
        );
    }
    let eave = y + height;
    facade_columns(mesh, frame, half, floor_height, style);
    // A photographed triangular roofline belongs to the street facade.
    // Rotate the authored gable's ridge so its end faces the entrance;
    // ordinary regional cottages still use their long, street-side eaves.
    let (roof_frame, roof_half) = if !vernacular && style.roof == RoofForm::Gabled {
        (frame.turn(FRAC_PI_2), [z, x])
    } else {
        (frame, half)
    };
    let peak = roof_for_style(
        mesh,
        roof_frame,
        roof_half,
        eave,
        BuildingStyle { height, ..style },
    );
    if recipe == Recipe::Guildhall {
        sun_finial(mesh, frame, peak, (radius * 0.15).clamp(0.16, 0.38));
    }
    if recipe == Recipe::Market {
        market_awning(
            mesh,
            frame,
            half,
            radius,
            (y + floor_height).min(2.3),
            style,
        );
    }
    if radius > 1.45
        && recipe != Recipe::Market
        && !matches!(style.roof, RoofForm::Dome | RoofForm::Spire)
    {
        frame.block(
            mesh,
            [x * 0.55, eave - 0.15, -z * 0.35],
            [0.22, 0.65 + z * 0.55, 0.22],
            tint(style.wall, 0.75),
        );
        frame.block(
            mesh,
            [x * 0.55, eave + 0.47 + z * 0.55, -z * 0.35],
            [0.29, 0.075, 0.29],
            style.trim,
        );
    }
    if matches!(recipe, Recipe::Market | Recipe::Guildhall) {
        let lamp = frame.point([x * 0.62, y + floor_height * 0.58, z + 0.07]);
        lantern(mesh, lamp, 0.60);
    }
}

pub(super) fn civil_building(
    mesh: &mut Mesh,
    frame: Frame,
    radius: f32,
    region: Region,
    recipe: Recipe,
    rng: &mut Random,
) {
    let mut style = BuildingStyle::regional(region, radius, rng);
    // Vernacular roof pitches, proportions and local pigments distinguish
    // cottages from ceremonial buildings and from one another.
    if recipe == Recipe::House {
        let wood = matches!(region, Region::Forest | Region::Meadow);
        style.frontage = rng.range(1.38, 1.95);
        style.window_bays = (radius * 1.65).round().clamp(2., 5.) as u8;
        // The 2.4 m collision cylinder reaches the eaves of the ordinary
        // dwelling. Its pitched roof and attic remain decorative skyline.
        style.storeys = 1;
        style.height = 2.15;
        style.columns = if radius > 3.1 && rng.sample() > 0.7 {
            2
        } else {
            0
        };
        if wood {
            style.roof = if rng.sample() >= 0.36 {
                RoofForm::Gabled
            } else {
                RoofForm::Hipped
            };
            style.roof_rise = rng.range(0.34, 0.56);
            let wood_roofs = [[0.41, 0.20, 0.10], [0.35, 0.31, 0.22], roof_color(region)];
            style.roof_color = tint(
                wood_roofs[(rng.sample() * 3.).floor() as usize],
                rng.range(0.90, 1.08),
            );
            style.wall = blend(style.wall, [0.89, 0.78, 0.56], 0.32);
        } else if region == Region::Steppe {
            // Modest adobe homes have shaded flat roofs, with domed roofs
            // reserved primarily for the civic skyline.
            style.roof = if radius >= 1.6 && rng.sample() > 0.84 {
                RoofForm::Dome
            } else {
                RoofForm::Terraced
            };
        }
    }
    if recipe == Recipe::Market && radius < 2.0 {
        market_stall(mesh, frame, radius, region, style);
        return;
    }
    match recipe {
        Recipe::Market => {
            style.height = 1.58 + radius.min(2.) * 0.22;
            style.storeys = 1;
            style.frontage = 1.8;
            style.window_bays = 2;
            style.columns = 0;
        }
        Recipe::Guildhall => {
            style.height = (radius * 2.0 + 1.5).min(7.0);
            style.storeys = if radius >= 2.3 { 3 } else { 2 };
            style.window_bays = 3;
            style.columns = 4;
            style.frontage = 1.35;
        }
        _ => {}
    }
    residential(mesh, frame, radius, style, recipe, true, rng);
    if recipe == Recipe::Guildhall {
        let y = (0.25 + style.height.clamp(1.50, radius * 2.5 + 2.)) * 0.54;
        let z = (radius - 0.08).max(radius * 0.65) * 0.88
            / (style.frontage * style.frontage + 1.).sqrt();
        banner(
            mesh,
            frame,
            [0., y, z + 0.07],
            [(radius * 0.56).min(0.75), y.min(1.40)],
            cloth_color(region),
        );
    }
}

pub(super) fn colonnade(
    mesh: &mut Mesh,
    frame: Frame,
    radius: f32,
    region: Region,
    rng: &mut Random,
) {
    let style = BuildingStyle::regional(region, radius, rng);
    let x = radius * 0.68;
    let z = radius * 0.40;
    let base = 0.23;
    frame.block(
        mesh,
        [0., -0.22, 0.],
        [2.15 * x, 0.45, 2.15 * z],
        tint(style.wall, 0.76),
    );
    // Rear wall and engaged pillars frame a sheltered market loggia.
    frame.block(
        mesh,
        [0., base, -z * 0.69],
        [2. * x, 1.85, z * 0.42],
        style.wall,
    );
    for i in [-1., 0., 1.] {
        let p = frame.point([i * x * 0.79, base, z * 0.65]);
        let r = (radius * 0.15).min(0.20);
        mesh.lathe(
            p,
            &[
                (0., r * 1.25, style.wall),
                (0.12, r * 1.1, style.wall),
                (0.19, r * 0.82, GOLD),
                (1.66, r * 0.70, style.wall),
                (1.77, r * 1.12, style.wall),
                (1.85, r * 1.25, GOLD),
            ],
            8,
            frame.angle,
            0.04,
        );
    }
    frame.block(mesh, [0., 2.08, 0.], [2.15 * x, 0.18, 2.15 * z], style.wall);
    roof_for_style(mesh, frame, [x, z], 2.26, style);
}
