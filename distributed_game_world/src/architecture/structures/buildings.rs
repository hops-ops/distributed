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
        residential(mesh, frame, radius, self.bounded(), &mut Random::new(seed));
        mesh.placements.push(Placement {
            vertices: start..mesh.materials.len(),
            center: [origin[0], origin[2]],
            radius,
            elevation: origin[1],
            plant: None,
        });
    }
}

/// One wall's evenly spaced openings. The street door uses the same bay
/// centers as the landing, framing and engaged columns.
#[derive(Clone, Copy)]
struct Bays {
    count: u8,
    spacing: f32,
    panel_width: f32,
    door: bool,
}

impl Bays {
    fn new(half_width: f32, desired: u8, door: bool, columns: bool) -> Self {
        let slots = desired + u8::from(door);
        let count = slots.min((half_width * 2. / 0.32).floor().max(1.) as u8);
        let spacing = 1.65 * half_width / count as f32;
        // Make room for columns in the intervening wall piers.
        let panel_width = spacing * if columns { 0.70 } else { 0.78 };
        Self {
            count,
            spacing,
            panel_width,
            door,
        }
    }

    fn center(self, bay: u8) -> f32 {
        self.spacing * (bay as f32 + 0.5 - self.count as f32 * 0.5)
    }

    fn is_door(self, bay: u8) -> bool {
        self.door && bay == self.count / 2
    }

    fn outer_half(self) -> f32 {
        // Includes projecting lintel and sill.
        self.panel_width * 0.55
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
    let top = sill + height;
    let jamb = (width * 0.11).min(height * 0.10);
    let projection = (width * 0.095).min(0.055);
    let at = |x: f32, y: f32, relief: f32| frame.point([x, y, z + relief]);
    let ring = |[l, b, r, t]: [f32; 4], depth| {
        [
            at(l, b, depth),
            at(r, b, depth),
            at(r, t, depth),
            at(l, t, depth),
        ]
    };
    let rect = |mesh: &mut Mesh, bounds, depth, color, surface| {
        mesh.face_as(&ring(bounds, depth), color, surface);
    };
    let outer = [x - half, sill, x + half, top];
    let inner = [x - half + jamb, sill + jamb, x + half - jamb, top - jamb];
    let base = ring(outer, projection * 0.07);
    let raised = ring(outer, projection);
    let reveal = ring(inner, projection * 0.35);
    // A dark recessed lining and deep, chamfered timber surround catch
    // light on both the jamb and the edge of the frame.
    rect(
        mesh,
        inner,
        projection * 0.20,
        tint(style.trim, 0.28),
        Surface::Timber,
    );
    for i in 0..4 {
        let j = (i + 1) % 4;
        mesh.face_as(
            &[base[i], base[j], raised[j], raised[i]],
            tint(style.trim, 0.74),
            Surface::Timber,
        );
        mesh.face_as(
            &[raised[i], raised[j], reveal[j], reveal[i]],
            tint(style.trim, [0.91, 0.98, 1.12, 1.04][i]),
            Surface::Timber,
        );
    }

    let [l, b, r, t] = inner;
    let depth = projection * 0.39;
    if door {
        // Separate boards reveal the shadow lines between planks; hinges
        // and a projecting bronze latch read clearly from the street.
        let plank = (r - l) / 5.;
        let joint = (plank * 0.035).min(0.004);
        for (i, shade) in [0.73, 0.87, 0.79, 0.94, 0.83].into_iter().enumerate() {
            let a = l + plank * i as f32;
            rect(
                mesh,
                [a + joint, b, a + plank - joint, t],
                depth,
                tint(style.trim, shade),
                Surface::Timber,
            );
        }
        let hardware_depth = projection * 0.31;
        for f in [0.23, 0.76] {
            let y = b + (t - b) * f;
            frame.block_as(
                mesh,
                [l + (r - l) * 0.10, y, z + depth],
                [(r - l) * 0.20, jamb * 0.48, hardware_depth],
                tint(style.trim, 0.47),
                Surface::Metal,
            );
        }
        let latch_x = l + (r - l) * 0.82;
        let latch_y = b + (t - b) * 0.52;
        frame.block_as(
            mesh,
            [latch_x, latch_y - jamb * 0.8, z + depth],
            [jamb * 0.72, jamb * 1.60, hardware_depth],
            tint(GOLD, 0.64),
            Surface::Metal,
        );
        frame.block_as(
            mesh,
            [
                latch_x - jamb * 0.32,
                latch_y,
                z + depth + hardware_depth * 0.6,
            ],
            [jamb * 1.26, jamb * 0.34, hardware_depth],
            GOLD,
            Surface::Metal,
        );
    } else {
        let middle = b + (t - b) * 0.58;
        let bar = (width * 0.038).min((t - b) * 0.10);
        let first = mesh.materials.len();
        for (i, bounds) in [
            [l, b, x - bar, middle - bar],
            [x + bar, b, r, middle - bar],
            [l, middle + bar, x - bar, t],
            [x + bar, middle + bar, r, t],
        ]
        .into_iter()
        .enumerate()
        {
            rect(
                mesh,
                bounds,
                depth,
                tint(style.window_color, [0.78, 0.96, 1.03, 0.88][i]),
                Surface::Crystal,
            );
        }
        mesh.windows.push(first..mesh.materials.len());
        rect(
            mesh,
            [x - bar, b, x + bar, t],
            projection * 0.68,
            style.trim,
            Surface::Timber,
        );
        rect(
            mesh,
            [l, middle - bar, x - bar, middle + bar],
            projection * 0.68,
            style.trim,
            Surface::Timber,
        );
        rect(
            mesh,
            [x + bar, middle - bar, r, middle + bar],
            projection * 0.68,
            style.trim,
            Surface::Timber,
        );
    }

    let threshold = if door {
        height * 0.04 / 0.78
    } else {
        jamb * 0.55
    };
    frame.block_as(
        mesh,
        [x, sill - threshold, z + projection * 0.38],
        [width * 1.10, threshold + jamb * 0.21, projection * 1.9],
        tint(style.wall, 1.13),
        Surface::Masonry,
    );
    frame.block_as(
        mesh,
        [x, top - jamb * 0.32, z + projection * 0.39],
        [width * 1.10, jamb * 0.68, projection * 1.75],
        style.trim,
        Surface::Timber,
    );
}

fn rectangular_roof(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    eave: f32,
    rise: f32,
    style: BuildingStyle,
) {
    // The wall is inscribed in at most 88% of the reserved radius.
    // Preserve a small overhang even when the eaves reach collision height.
    let [x, z] = half.map(|v| v * 1.13);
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

fn roof_for_style(mesh: &mut Mesh, frame: Frame, half: [f32; 2], eave: f32, style: BuildingStyle) {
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
            }
        }
    }
}

/// Real shafts, plinths and capitals engage the front wall. Their centers
/// lie between the visible window bays, and their circular projection
/// remains inside the original collision circle.
fn facade_columns(
    mesh: &mut Mesh,
    frame: Frame,
    half: [f32; 2],
    floor_height: f32,
    style: BuildingStyle,
    bays: Bays,
) {
    if style.columns == 0 {
        return;
    }
    let [x, z] = half;
    let edge = (x * 0.12).clamp(0.035, 0.13);
    let height = (floor_height * 0.91).max(0.4);
    // Use the solid intervals between the openings, including the two
    // end piers. Keep the widest capital clear of window and door trim.
    let mut piers = Vec::new();
    let mut lo = -x + edge;
    for bay in 0..=bays.count {
        let hi = if bay == bays.count {
            x - edge
        } else {
            bays.center(bay) - bays.outer_half()
        };
        let radius = ((hi - lo) / 3.0).min(0.095);
        if radius >= 0.012 {
            piers.push(((lo + hi) * 0.5, radius));
        }
        lo = bays.center(bay) + bays.outer_half();
    }
    let count = usize::from(style.columns).min(piers.len());
    if count == 0 {
        return;
    }
    for i in 0..count {
        let index = if count == 1 {
            piers.len() / 2
        } else {
            i * (piers.len() - 1) / (count - 1)
        };
        let (u, radius) = piers[index];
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
    let relief = piers.iter().map(|p| p.1).fold(0., f32::max);
    frame.block_as(
        mesh,
        [0., 0.25 + height, z + relief * 0.28],
        [2.03 * x, 0.07, relief * 2.30],
        tint(style.wall, 1.17),
        Surface::Masonry,
    );
}

fn residential(mesh: &mut Mesh, frame: Frame, radius: f32, style: BuildingStyle, rng: &mut Random) {
    // Use an inscribed rectangle with room for projecting frame and sill.
    let extent = (radius - 0.08).max(radius * 0.65) * 0.88;
    let z = extent / (style.frontage * style.frontage + 1.).sqrt();
    let x = z * style.frontage;
    let half = [x, z];
    frame.block(
        mesh,
        [0., -0.34, 0.],
        [2.12 * x, 0.46, 2.12 * z],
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
        if floor > 0 {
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
            // get a separate entrance bay on the ground floor.
            let door = floor == 0 && side == 0;
            let columns = door && style.columns > 0;
            let bays = Bays::new(width, desired, door, columns);
            for bay in 0..bays.count {
                let door = bays.is_door(bay);
                let sill = base + floor_height * if door { 0.04 } else { 0.34 };
                let window_height = floor_height * if door { 0.78 } else { 0.49 };
                panel(
                    mesh,
                    f,
                    [bays.center(bay), sill, depth],
                    [bays.panel_width, window_height],
                    style,
                    door,
                );
            }
        }
    }
    let eave = y + height;
    let street_bays = Bays::new(x, style.window_bays, true, style.columns > 0);
    facade_columns(mesh, frame, half, floor_height, style, street_bays);
    // A photographed triangular roofline belongs to the street facade.
    // Rotate the gable's ridge so its end faces the entrance.
    let (roof_frame, roof_half) = if style.roof == RoofForm::Gabled {
        (frame.turn(FRAC_PI_2), [z, x])
    } else {
        (frame, half)
    };
    roof_for_style(
        mesh,
        roof_frame,
        roof_half,
        eave,
        BuildingStyle { height, ..style },
    );
    if radius > 1.45 && !matches!(style.roof, RoofForm::Dome | RoofForm::Spire) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        origin: [0.; 3],
        angle: 0.,
    };

    #[test]
    fn decoration_keeps_every_door_and_window_bay_clear() {
        let style = BuildingStyle {
            columns: 6,
            ..BuildingStyle::regional(Region::Meadow, 2.5, &mut Random::new(51))
        };
        let base = 0.25;
        let floor_height = 2.15;
        for width in [0.20, 0.42, 0.8, 1.15, 2.55] {
            let depth = width * 0.60;
            for desired in 1..=6 {
                let bays = Bays::new(width, desired, true, true);
                let mut columns = Mesh::default();
                facade_columns(
                    &mut columns,
                    FRAME,
                    [width, depth],
                    floor_height,
                    style,
                    bays,
                );
                for tri in columns.indices.as_chunks::<3>().0 {
                    let points = tri.map(|i| columns.positions.as_chunks::<3>().0[i as usize]);
                    if points.iter().all(|p| p[1] >= base + floor_height * 0.90) {
                        continue; // The frieze spans above the lintels.
                    }
                    let lo = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
                    let hi = points
                        .iter()
                        .map(|p| p[0])
                        .fold(f32::NEG_INFINITY, f32::max);
                    for bay in 0..bays.count {
                        let x = bays.center(bay);
                        assert!(hi <= x - bays.outer_half() || lo >= x + bays.outer_half());
                    }
                }
            }
        }
    }

    #[test]
    fn window_panes_have_recessed_glazing_and_a_contiguous_order() {
        let style = BuildingStyle::regional(Region::Forest, 2., &mut Random::new(12));
        let mut mesh = Mesh::default();
        panel(&mut mesh, FRAME, [0., 0.75, 0.8], [0.60, 1.0], style, false);
        assert_eq!(mesh.windows.len(), 1);
        let window = mesh.windows[0].clone();
        assert_eq!(window.len(), 16);
        assert!(mesh.materials[window.clone()]
            .iter()
            .all(|s| *s == Surface::Crystal));
        let panes = &mesh.positions.as_chunks::<3>().0[window];
        let z = panes[0][2];
        for (i, pane) in panes.as_chunks::<4>().0.iter().enumerate() {
            assert!(pane[0][0] < pane[1][0] && pane[0][1] < pane[3][1]);
            assert!(pane.iter().all(|p| p[2] == z));
            assert_eq!(pane[0][0] > 0., i % 2 == 1);
            assert_eq!(pane[0][1] > 1.25, i / 2 == 1);
        }
        assert!(mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[2] > z + 0.025));

        let mut door = Mesh::default();
        panel(&mut door, FRAME, [0., 0.75, 0.8], [0.60, 1.0], style, true);
        assert!(door.windows.is_empty());
        assert!(
            door.materials
                .iter()
                .filter(|&&s| s == Surface::Metal)
                .count()
                >= 60
        );
        assert!(!door.materials.contains(&Surface::Crystal));
    }

    #[test]
    fn authored_frontage_keeps_its_requested_windows_with_a_separate_door() {
        let radius = 3.5;
        let style = BuildingStyle {
            frontage: 1.4,
            storeys: 1,
            height: 2.15,
            window_bays: 6,
            columns: 5,
            roof: RoofForm::Hipped,
            ..BuildingStyle::regional(Region::Meadow, radius, &mut Random::new(12))
        };
        let mut mesh = Mesh::default();
        style.emit(&mut mesh, [0.; 3], radius, 0., 1);
        let wall_z = (radius - 0.08) * 0.88 / (1. + style.frontage.powi(2)).sqrt();
        let front = mesh
            .windows
            .iter()
            .filter(|w| {
                mesh.positions.as_chunks::<3>().0[(*w).clone()]
                    .iter()
                    .all(|p| p[2] > wall_z)
            })
            .count();
        assert_eq!(front, 6);
        assert_eq!(mesh.windows.len(), 22);
        assert!(mesh.indices.len() < 21_000);
        assert!(mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[1] > 2.4 || p[0].hypot(p[2]) <= radius + 1e-5));
    }
}
