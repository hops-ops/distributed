//! A compact smithy and its animated workpieces. All rigid assets at rest
//! fit the host's surveyed 1.28 m collision circle.
use super::*;

pub const RADIUS: f32 = 1.28;
pub const CRUCIBLE: Point = [-0.53, 1.03, -0.43];
pub const MOLD: Point = [-0.53, 0.71, 0.43];
pub const ANVIL: Point = [0.39, 0.88, 0.43];
pub const ROCKET: Point = [0.57, 0.27, -0.48];
pub const FURNACE_MOUTH: Point = [-0.53, 0.50, -0.08];

/// Normalized mass transfer during the authoritative pour animation. The
/// crucible retains exactly the mass that has not entered the mold. Flow
/// is proportional to the derivative of the smooth delivered-mass curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Casting {
    pub delivered: f64,
    pub retained: f64,
    pub flow: f64,
    pub tilt: f64,
    pub carry: f64,
}

impl Casting {
    pub fn at(seconds: f64, completion: f64) -> Self {
        let smooth = |a: f64, b: f64| {
            let u = ((seconds - a) / (b - a)).clamp(0., 1.);
            u * u * (3. - 2. * u)
        };
        let u = ((seconds - 0.72) / 2.).clamp(0., 1.);
        let delivered = u * u * (3. - 2. * u);
        Self {
            delivered,
            retained: 1. - delivered,
            flow: 4. * u * (1. - u),
            tilt: 0.95 * smooth(0.32, 0.98) * (1. - smooth(2.75, 3.3)),
            carry: smooth(0., 0.55) * (1. - smooth(3.15, completion.max(3.16))),
        }
    }

    /// Move the vessel from the furnace to a point just behind the mold.
    pub fn crucible(self) -> [f64; 3] {
        let destination = [
            f64::from(MOLD[0]),
            f64::from(MOLD[1]) + 0.43,
            f64::from(MOLD[2]) - 0.40,
        ];
        std::array::from_fn(|i| {
            f64::from(CRUCIBLE[i]) + (destination[i] - f64::from(CRUCIBLE[i])) * self.carry
        })
    }

    /// Tip the physical spout toward the mold. These dimensions match the
    /// authored lip in the crucible mesh.
    pub fn spout(self) -> [f64; 3] {
        let mut p = self.crucible();
        let (sin, cos) = self.tilt.sin_cos();
        p[1] += 0.213 * cos - 0.251 * sin;
        p[2] += 0.213 * sin + 0.251 * cos;
        p
    }

    pub fn mold_contact(self) -> [f64; 3] {
        [
            f64::from(MOLD[0]),
            f64::from(MOLD[1]) + 0.025 + 0.05 * self.delivered,
            f64::from(MOLD[2]),
        ]
    }

    /// Radius and surface height inside the tapered crucible. A tipped
    /// vessel exposes a smaller horizontal pool as its contents drain.
    pub fn pool(self) -> (f64, f64) {
        let radius = self.retained.sqrt() * (1. - 0.34 * self.tilt.sin());
        let height = 0.064 + 0.10 * self.retained;
        (radius, height)
    }

    /// Quadratic ballistic centreline. The lip supplies horizontal velocity
    /// and downward momentum, and gravity accelerates the hot metal toward
    /// the exact contact point. Its height descends monotonically to the mold.
    pub fn arc(start: [f64; 3], end: [f64; 3], u: f64) -> [f64; 3] {
        let u = u.clamp(0., 1.);
        let fall = (start[1] - end[1]).max(0.);
        let mut p = std::array::from_fn(|i| start[i] + (end[i] - start[i]) * u);
        p[1] += 0.72 * fall * u * (1. - u);
        p
    }
}

const IRON: Color = [0.19, 0.20, 0.23];
const STEEL: Color = [0.58, 0.60, 0.63];
const BRASS: Color = [0.77, 0.46, 0.19];
const COPPER: Color = [0.75, 0.38, 0.16];
const BRICK: Color = [0.66, 0.34, 0.19];
const COAL: Color = [0.12, 0.075, 0.056];

/// Rigid geometry is emitted once. The host moves individual parts as the
/// authoritative workshop changes stage.
pub struct FoundryAssets {
    pub foundation: Mesh,
    pub crucible: Mesh,
    pub liquid: Mesh,
    pub billet: Mesh,
    pub hammer: Mesh,
    pub electrode: Mesh,
    pub rocket: Mesh,
    pub fins: Mesh,
    pub seam: Mesh,
    pub stream: Mesh,
    pub spark: Mesh,
}

fn block(mesh: &mut Mesh, center: Point, size: Point, color: Color, surface: Surface) {
    let [w, h, d] = size.map(|v| v * 0.5);
    let ring = |y| [[w, y, d], [-w, y, d], [-w, y, -d], [w, y, -d]].map(|p| add(center, p));
    let lower = ring(-h);
    let upper = ring(h);
    mesh.join_as(&lower, &upper, color, surface);
    mesh.top_as(&upper, tint(color, 1.12), surface);
    mesh.face_as(&lower, tint(color, 0.78), surface);
}

fn furnace(mesh: &mut Mesh, stone: Color, rng: &mut Random) {
    let p = [CRUCIBLE[0], 0., CRUCIBLE[2]];
    mesh.lathe_as(
        p,
        &[
            (0.04, 0.41, tint(stone, 0.65)),
            (0.10, 0.41, stone),
            (0.15, 0.36, stone),
        ],
        16,
        0.,
        0.,
        Surface::Masonry,
    );
    // An outer refractory brick cylinder with a genuinely open firebox.
    let count = 16;
    for row in 0..7 {
        let y = 0.15 + row as f32 * 0.115;
        let r = 0.36 - row as f32 * 0.008;
        for i in 0..count {
            let a = TAU * i as f32 / count as f32 + 0.007;
            let b = TAU * (i + 1) as f32 / count as f32 - 0.007;
            let middle = (a + b) * 0.5;
            if row < 4 && middle.sin() > 0.67 {
                continue;
            }
            let at = |q: f32, h: f32, d: f32| add(p, [q.cos() * d, h, q.sin() * d]);
            let lo = [
                at(a, y, r),
                at(b, y, r),
                at(b, y, r - 0.10),
                at(a, y, r - 0.10),
            ];
            let hi = [
                at(a, y + 0.106, r),
                at(b, y + 0.106, r),
                at(b, y + 0.106, r - 0.10),
                at(a, y + 0.106, r - 0.10),
            ];
            let pigment = tint(BRICK, rng.range(0.78, 1.18));
            for j in 0..4 {
                let k = (j + 1) % 4;
                mesh.face(&[lo[j], hi[j], hi[k], lo[k]], pigment);
            }
            mesh.top(&hi, tint(pigment, 1.10));
        }
    }
    // Dark inner lining, sill and carved arch above the opening.
    block(
        mesh,
        add(p, [0., 0.34, -0.10]),
        [0.42, 0.40, 0.15],
        COAL,
        Surface::Rock,
    );
    block(
        mesh,
        add(p, [0., 0.19, 0.16]),
        [0.37, 0.08, 0.30],
        IRON,
        Surface::Metal,
    );
    let front = p[2] + 0.29;
    for i in 0..11 {
        let a = std::f32::consts::PI * i as f32 / 11. + 0.013;
        let b = std::f32::consts::PI * (i + 1) as f32 / 11. - 0.013;
        let at = |r: f32, t: f32, z: f32| [p[0] + r * t.cos(), 0.42 + r * t.sin(), front + z];
        let quad = [
            at(0.20, a, 0.03),
            at(0.27, a, 0.03),
            at(0.27, b, 0.03),
            at(0.20, b, 0.03),
        ];
        mesh.face(&quad, tint(stone, rng.range(0.78, 1.08)));
        mesh.face(
            &[quad[0], quad[3], at(0.20, b, -0.08), at(0.20, a, -0.08)],
            tint(stone, 0.75),
        );
    }
    mesh.lathe_tagged(
        p,
        &[
            (0.90, 0.30, IRON, Surface::Metal),
            (0.95, 0.33, COPPER, Surface::Metal),
            (0.99, 0.32, STEEL, Surface::Metal),
            (1.03, 0.23, COAL, Surface::Rock),
        ],
        16,
        0.,
        0.,
    );
    // Short chimney and heat-dark copper vent elbow.
    let flue = add(p, [-0.17, 0., -0.11]);
    mesh.lathe_as(
        flue,
        &[
            (0.82, 0.085, IRON),
            (1.10, 0.07, COPPER),
            (1.48, 0.07, IRON),
            (1.50, 0.12, COPPER),
            (1.55, 0.11, IRON),
            (1.55, 0.075, COAL),
            (1.49, 0.075, COAL),
        ],
        10,
        0.,
        0.,
        Surface::Metal,
    );
    for i in 0..6 {
        let a = TAU * i as f32 / 6.;
        mesh.lathe_as(
            add(p, [a.cos() * 0.31, 0.95, a.sin() * 0.31]),
            &[(0., 0.024, BRONZE), (0.035, 0.017, GOLD)],
            6,
            0.,
            0.,
            Surface::Metal,
        );
    }
}

fn anvil(mesh: &mut Mesh, stone: Color) {
    let p = [ANVIL[0], 0., ANVIL[2]];
    mesh.lathe_as(
        p,
        &[
            (0.05, 0.25, BARK),
            (0.11, 0.26, BRONZE),
            (0.17, 0.24, BARK),
            (0.50, 0.23, BARK),
            (0.55, 0.245, IRON),
            (0.58, 0.21, stone),
        ],
        12,
        0.,
        0.08,
        Surface::Timber,
    );
    mesh.lathe_as(
        p,
        &[(0.53, 0.25, IRON), (0.57, 0.25, STEEL)],
        12,
        0.,
        0.,
        Surface::Metal,
    );
    for sign in [-1., 1.] {
        block(
            mesh,
            add(p, [sign * 0.10, 0.60, 0.]),
            [0.16, 0.10, 0.30],
            IRON,
            Surface::Metal,
        );
    }
    block(
        mesh,
        add(p, [0., 0.70, 0.]),
        [0.18, 0.22, 0.19],
        IRON,
        Surface::Metal,
    );
    block(
        mesh,
        add(p, [-0.035, 0.84, 0.]),
        [0.40, 0.075, 0.22],
        STEEL,
        Surface::Metal,
    );
    mesh.limb_as(
        add(p, [0.145, 0.82, 0.]),
        add(p, [0.44, 0.855, 0.]),
        [0.10, 0.008],
        STEEL,
        12,
        Surface::Metal,
    );
    // A square hardy hole on the polished heel.
    mesh.face_as(
        &[
            add(p, [-0.18, 0.879, -0.05]),
            add(p, [-0.18, 0.879, 0.02]),
            add(p, [-0.11, 0.879, 0.02]),
            add(p, [-0.11, 0.879, -0.05]),
        ],
        COAL,
        Surface::Metal,
    );
}

fn mold_table(mesh: &mut Mesh) {
    let p = [MOLD[0], 0., MOLD[2]];
    for x in [-0.21, 0.21] {
        for z in [-0.14, 0.14] {
            block(
                mesh,
                add(p, [x, 0.34, z]),
                [0.07, 0.60, 0.07],
                BARK,
                Surface::Timber,
            );
        }
    }
    block(
        mesh,
        add(p, [0., 0.64, 0.]),
        [0.56, 0.10, 0.41],
        BARK,
        Surface::Timber,
    );
    block(
        mesh,
        add(p, [0., 0.695, 0.]),
        [0.45, 0.05, 0.29],
        IRON,
        Surface::Metal,
    );
    for z in [-0.12, 0.12] {
        block(
            mesh,
            add(p, [0., 0.735, z]),
            [0.45, 0.07, 0.047],
            STEEL,
            Surface::Metal,
        );
    }
    for x in [-0.205, 0.205] {
        block(
            mesh,
            add(p, [x, 0.735, 0.]),
            [0.045, 0.07, 0.20],
            STEEL,
            Surface::Metal,
        );
    }
    // Bronze ladle and tongs beside the mold.
    mesh.limb_as(
        add(p, [-0.27, 0.72, 0.16]),
        add(p, [0.22, 0.72, 0.16]),
        [0.016, 0.012],
        COPPER,
        7,
        Surface::Metal,
    );
    for z in [-0.17, -0.12] {
        mesh.limb_as(
            add(p, [-0.24, 0.70, z]),
            add(p, [0.13, 0.72, z]),
            [0.013, 0.017],
            IRON,
            6,
            Surface::Metal,
        );
    }
}

fn launch_rail(mesh: &mut Mesh, stone: Color) {
    let [x, _, z] = ROCKET;
    let p = [x, 0., z];
    mesh.lathe_tagged(
        p,
        &[
            (0.055, 0.30, tint(stone, 0.72), Surface::Masonry),
            (0.12, 0.30, IRON, Surface::Metal),
            (0.16, 0.27, COPPER, Surface::Metal),
            (0.23, 0.24, IRON, Surface::Metal),
            (0.23, 0.15, COAL, Surface::Rock),
        ],
        12,
        0.,
        0.,
    );
    // Twin rails and short launch gantry, leaving the rocket free to climb.
    for a in [-0.20, 0.20] {
        let at = [x + a, 0.18, z - 0.15];
        mesh.limb_as(
            at,
            [x + a, 1.60, z - 0.15],
            [0.033, 0.033],
            IRON,
            8,
            Surface::Metal,
        );
        mesh.limb_as(
            at,
            [x + a, 0.50, z - 0.30],
            [0.025, 0.025],
            COPPER,
            6,
            Surface::Metal,
        );
        for y in [0.44, 0.92, 1.32] {
            mesh.limb_as(
                [x + a, y, z - 0.15],
                [x + a * 0.72, y, z + 0.03],
                [0.018, 0.014],
                BRASS,
                6,
                Surface::Metal,
            );
        }
    }
    for y in [0.33, 0.71, 1.13, 1.56] {
        mesh.limb_as(
            [x - 0.20, y, z - 0.15],
            [x + 0.20, y, z - 0.15],
            [0.023, 0.023],
            STEEL,
            6,
            Surface::Metal,
        );
    }
}

fn crucible() -> Mesh {
    let mut m = Mesh::default();
    m.lathe_tagged(
        [0.; 3],
        &[
            (0., 0.12, COAL, Surface::Rock),
            (0.04, 0.16, IRON, Surface::Metal),
            (0.18, 0.19, COAL, Surface::Rock),
            (0.23, 0.20, COPPER, Surface::Metal),
            (0.25, 0.195, STEEL, Surface::Metal),
            (0.25, 0.16, COAL, Surface::Rock),
            (0.05, 0.135, COAL, Surface::Rock),
            (0.05, 0., COAL, Surface::Rock),
        ],
        16,
        0.,
        0.,
    );
    for x in [-1., 1.] {
        m.limb_as(
            [x * 0.18, 0.18, 0.],
            [x * 0.26, 0.24, 0.],
            [0.025, 0.018],
            STEEL,
            7,
            Surface::Metal,
        );
    }
    m.face_as(
        &[
            [-0.045, 0.24, 0.15],
            [0.045, 0.24, 0.15],
            [0.036, 0.21, 0.25],
            [-0.036, 0.21, 0.25],
        ],
        STEEL,
        Surface::Metal,
    );
    m
}

fn rocket() -> Mesh {
    let mut m = Mesh::default();
    m.lathe_tagged(
        [0.; 3],
        &[
            (0., 0.13, IRON, Surface::Metal),
            (0.035, 0.15, COPPER, Surface::Metal),
            (0.13, 0.105, IRON, Surface::Metal),
            (0.18, 0.14, STEEL, Surface::Metal),
            (0.24, 0.145, GOLD, Surface::Metal),
            (0.42, 0.145, COPPER, Surface::Metal),
            (0.46, 0.155, IRON, Surface::Metal),
            (0.50, 0.145, STEEL, Surface::Metal),
            (1.00, 0.145, [0.81, 0.82, 0.77], Surface::Metal),
            (1.04, 0.145, COPPER, Surface::Metal),
            (1.08, 0.145, GOLD, Surface::Metal),
            (1.20, 0.096, [0.81, 0.82, 0.77], Surface::Metal),
            (1.39, 0.005, GOLD, Surface::Metal),
        ],
        20,
        0.,
        0.,
    );
    for i in 0..8 {
        let (s, c) = (TAU * i as f32 / 8.).sin_cos();
        for y in [0.25, 0.45, 1.045] {
            m.limb_as(
                [c * 0.14, y, s * 0.14],
                [c * 0.151, y, s * 0.151],
                [0.014, 0.012],
                BRONZE,
                5,
                Surface::Metal,
            );
        }
    }
    // Small quartz instrument port with an ornate copper bezel.
    m.limb_as(
        [0., 0.83, 0.137],
        [0., 0.83, 0.162],
        [0.054, 0.054],
        COPPER,
        12,
        Surface::Metal,
    );
    m.limb_as(
        [0., 0.83, 0.163],
        [0., 0.83, 0.167],
        [0.045, 0.045],
        TEAL,
        12,
        Surface::Crystal,
    );
    m
}

fn fins() -> Mesh {
    let mut m = Mesh::default();
    for i in 0..3 {
        let (s, c) = (TAU * i as f32 / 3.).sin_cos();
        let at = |r: f32, y: f32, t: f32| [r * c - t * s, y, r * s + t * c];
        let front = [
            at(0.13, 0.10, 0.013),
            at(0.29, 0.035, 0.013),
            at(0.265, 0.19, 0.013),
            at(0.14, 0.49, 0.013),
        ];
        let back = [
            at(0.13, 0.10, -0.013),
            at(0.29, 0.035, -0.013),
            at(0.265, 0.19, -0.013),
            at(0.14, 0.49, -0.013),
        ];
        m.face_as(&front, COPPER, Surface::Metal);
        m.face_as(
            &[back[3], back[2], back[1], back[0]],
            COPPER,
            Surface::Metal,
        );
        for j in 0..4 {
            let k = (j + 1) % 4;
            m.face_as(
                &[front[j], back[j], back[k], front[k]],
                GOLD,
                Surface::Metal,
            );
        }
    }
    m
}

/// A compact masonry and metal workshop with separate tools and workpieces
/// for pouring, forging, welding and launch.
pub fn foundry_assets(region: Region, seed: u32) -> FoundryAssets {
    let stone = Palette::for_region(region).stone;
    let mut rng = Random::new(seed);
    let mut foundation = Mesh::default();
    foundation.lathe_tagged(
        [0.; 3],
        &[
            (-0.26, 1.22, stone, Surface::Masonry),
            (0.045, 1.22, tint(stone, 0.82), Surface::Masonry),
            (0.07, 1.19, DEEP_TEAL, Surface::Roof),
            (0.075, 1.12, stone, Surface::Masonry),
        ],
        32,
        0.,
        0.,
    );
    // Patterned radial paving connects the court to the surrounding temple
    // lanes. Narrow dark joints expose the stone substrate between blocks.
    for (inner, outer) in [
        (0.0_f32, 0.38_f32),
        (0.39, 0.75),
        (0.76, 1.08),
        (1.09, 1.17),
    ] {
        let count = if inner == 0. { 8 } else { 16 };
        for i in 0..count {
            let a = TAU * i as f32 / count as f32 + 0.008;
            let b = TAU * (i + 1) as f32 / count as f32 - 0.008;
            let at = |r: f32, t: f32| [r * t.cos(), 0.082, r * t.sin()];
            let color = if inner > 1. && i % 2 == 0 {
                DEEP_TEAL
            } else {
                tint(stone, rng.range(0.79, 1.17))
            };
            let role = if inner > 1. && i % 2 == 0 {
                Surface::Roof
            } else {
                Surface::Masonry
            };
            if inner == 0. {
                foundation.face_as(&[[0., 0.082, 0.], at(outer, b), at(outer, a)], color, role);
            } else {
                foundation.face_as(
                    &[at(inner, a), at(inner, b), at(outer, b), at(outer, a)],
                    color,
                    role,
                );
            }
        }
    }
    furnace(&mut foundation, stone, &mut rng);
    mold_table(&mut foundation);
    anvil(&mut foundation, stone);
    launch_rail(&mut foundation, stone);

    let mut liquid = Mesh::default();
    liquid.lathe_as(
        [0.; 3],
        &[
            (0., 0.14, [0.93, 0.19, 0.015]),
            (0.02, 0.145, [1., 0.43, 0.04]),
            (0.035, 0.12, [1., 0.76, 0.19]),
            (0.038, 0.0, [1., 0.89, 0.42]),
        ],
        16,
        0.,
        0.,
        Surface::Crystal,
    );

    let mut billet = Mesh::default();
    block(
        &mut billet,
        [0., 0.025, 0.],
        [0.36, 0.05, 0.16],
        STEEL,
        Surface::Metal,
    );
    let mut hammer = Mesh::default();
    block(
        &mut hammer,
        [0., 0.08, 0.],
        [0.16, 0.16, 0.13],
        IRON,
        Surface::Metal,
    );
    block(
        &mut hammer,
        [0., 0.01, 0.],
        [0.155, 0.035, 0.13],
        STEEL,
        Surface::Metal,
    );
    hammer.limb_as(
        [0.05, 0.07, 0.],
        [0.54, 0.11, 0.025],
        [0.024, 0.016],
        BARK,
        8,
        Surface::Timber,
    );
    let mut electrode = Mesh::default();
    electrode.limb_as(
        [0.; 3],
        [0., 0.25, 0.],
        [0.012, 0.026],
        COPPER,
        8,
        Surface::Metal,
    );
    electrode.limb_as(
        [0., 0.22, 0.],
        [0.03, 0.38, 0.02],
        [0.035, 0.035],
        IRON,
        8,
        Surface::Metal,
    );
    let mut seam = Mesh::default();
    for i in 0..14 {
        seam.lathe_as(
            [0., i as f32 * 0.035, 0.],
            &[
                (0., 0.015, [1., 0.19, 0.015]),
                (0.017, 0.018, [1., 0.57, 0.07]),
                (0.023, 0.006, [1., 0.92, 0.48]),
            ],
            6,
            0.,
            0.,
            Surface::Crystal,
        );
    }
    let mut stream = Mesh::default();
    stream.limb_as(
        [0.; 3],
        [0., 1., 0.],
        [0.020, 0.020],
        [1., 0.43, 0.05],
        8,
        Surface::Crystal,
    );
    let mut spark = Mesh::default();
    spark.lathe_as(
        [0.; 3],
        &[
            (-0.5, 0., [0.96, 0.15, 0.02]),
            (-0.06, 0.014, [1., 0.47, 0.05]),
            (0.10, 0.017, [1., 0.93, 0.60]),
            (0.5, 0., [1., 0.82, 0.40]),
        ],
        5,
        0.,
        0.,
        Surface::Crystal,
    );
    FoundryAssets {
        foundation,
        crucible: crucible(),
        liquid,
        billet,
        hammer,
        electrode,
        rocket: rocket(),
        fins: fins(),
        seam,
        stream,
        spark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn casting_conserves_mass_and_stops_before_returning_the_crucible() {
        let mut previous = Casting::at(0., 3.85);
        assert_eq!(previous.delivered, 0.);
        for tick in 1..=385 {
            let t = tick as f64 * 0.01;
            let next = Casting::at(t, 3.85);
            assert!((next.retained + next.delivered - 1.).abs() < 1e-12);
            assert!(next.delivered >= previous.delivered && next.retained <= previous.retained);
            assert!((0. ..=1.).contains(&next.flow));
            assert!((0. ..=1.).contains(&next.pool().0));
            if next.flow > 0. {
                assert!(next.carry > 0.99 && next.tilt > 0.5);
                assert!((0. ..1.).contains(&next.retained));
                let start = next.spout();
                let impact = next.mold_contact();
                assert!(start[1] > impact[1] + 0.2 && start[2] < impact[2]);
                assert!(start[0].hypot(start[2]) < f64::from(RADIUS));
                assert!(impact[0].hypot(impact[2]) < f64::from(RADIUS));
            }
            if t >= 2.72 {
                assert_eq!(next.delivered, 1.);
                assert_eq!(next.flow, 0.);
                assert_eq!(next.pool().0, 0.);
            }
            previous = next;
        }
        assert_eq!(previous.tilt, 0.);
        assert!(previous.carry < 1e-10);
    }

    #[test]
    fn molten_stream_has_gravity_curvature_and_exact_contact() {
        let start = [-0.53, 1.15, 0.33];
        let end = [-0.53, 0.75, 0.43];
        assert_eq!(Casting::arc(start, end, 0.), start);
        let contact = Casting::arc(start, end, 1.);
        assert!(contact.iter().zip(end).all(|(&a, b)| (a - b).abs() < 1e-12));
        let midpoint = Casting::arc(start, end, 0.5);
        assert!(midpoint[1] > (start[1] + end[1]) * 0.5);
        let mut last = start;
        for i in 1..=32 {
            let point = Casting::arc(start, end, i as f64 / 32.);
            assert!(point[1] < last[1] && point[2] > last[2]);
            last = point;
        }
    }

    #[test]
    fn forge_and_rocket_hardware_fits_the_reserved_site() {
        let assets = foundry_assets(Region::Steppe, 17);
        for &[x, y, z] in assets.foundation.positions.as_chunks::<3>().0 {
            assert!(
                x.hypot(z) <= RADIUS,
                "fixture extends past its site: {x}, {y}, {z}"
            );
        }
        for (mesh, origin) in [
            (&assets.crucible, CRUCIBLE),
            (&assets.rocket, ROCKET),
            (&assets.fins, ROCKET),
            (&assets.billet, ANVIL),
        ] {
            for &point in mesh.positions.as_chunks::<3>().0 {
                let [x, y, z] = add(point, origin);
                assert!(
                    x.hypot(z) <= RADIUS,
                    "workpiece extends past its site: {x}, {y}, {z}"
                );
            }
        }
        assert!(assets.foundation.indices.len() / 3 < 4000);
    }
}
