//! Articulated sun wardens, authored feet-first and facing +X.
//! Layered metal plates, textile folds and gemstone details are native facets.
//! Negative UV.x identifies rigid joints and deformable cloth for the host.
use std::f32::consts::TAU;

type Vec3 = [f32; 3];
type Ring = (Vec3, [f32; 2]);

pub(crate) struct Actor {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub uv: Vec<f32>,
    segment: Segment,
}

/// All geometry on one part uses the same code, including edge trims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Segment {
    Torso = 1,
    LeftThigh,
    RightThigh,
    LeftBoot,
    RightBoot,
    LeftArm,
    RightArm,
    LeftHand,
    RightHand,
    Cloak,
    LeftSash,
    RightSash,
    Sword,
    FrontLeftLeg,
    FrontRightLeg,
    RearLeftLeg,
    RearRightLeg,
    FrontLeftPaw,
    FrontRightPaw,
    RearLeftPaw,
    RearRightPaw,
    LeftSkate,
    RightSkate,
}

impl Default for Actor {
    fn default() -> Self {
        Self {
            positions: vec![],
            colors: vec![],
            indices: vec![],
            uv: vec![],
            segment: Segment::Torso,
        }
    }
}

const BRASS: u32 = 0xc68c42;
const GOLD: u32 = 0xf4cd6a;
const DARK: u32 = 0x203137;
const TEAL: u32 = 0x359ca3;
const ARMOR: u32 = 0x286788;
const EDGE: u32 = 0x61b8bd;
const CLOTH: u32 = 0x245378;
const LEATHER: u32 = 0x654338;
const LINEN: u32 = 0xb79971;
const COPPER: u32 = 0xba6945;
const RUBY: u32 = 0xbb5c47;
const EYE: u32 = 0xb6fff0;
const SCARAB_EYE: u32 = 0xd9ff79;
const GUARDIAN_EYE: u32 = 0xffc96f;
const BOSS_EYE: u32 = 0xff9048;
const JEWEL: u32 = 0x31dcd0;

// UV.y marks the optical material per face. The joint remains in UV.x.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Finish {
    Matte = 0,
    Enamel,
    Bronze,
    Steel,
    Edge,
    Fuller,
    Gem,
    Signal,
}

impl Finish {
    fn for_color(color: u32) -> Self {
        match color {
            EYE | SCARAB_EYE | GUARDIAN_EYE | BOSS_EYE => Self::Signal,
            JEWEL => Self::Gem,
            BRASS | COPPER | GOLD => Self::Bronze,
            TEAL | ARMOR | EDGE => Self::Enamel,
            _ => Self::Matte,
        }
    }
}

impl Actor {
    fn face(&mut self, points: &[Vec3], color: u32, shade: f32) {
        self.finished_face(points, color, shade, Finish::for_color(color));
    }
    fn finished_face(&mut self, points: &[Vec3], color: u32, shade: f32, finish: Finish) {
        let first = (self.positions.len() / 3) as u32;
        let rgb = [16, 8, 0].map(|s| (((color >> s) & 255) as f32 / 255.0 * shade).min(1.0));
        for &point in points {
            self.positions.extend(point);
            self.colors.extend(rgb);
            self.uv
                .extend([-(self.segment as u8 as f32), finish as u8 as f32]);
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend([first, first + i, first + i + 1]);
        }
    }

    // An elliptic polygonal loft. Offset successive rings to tip a horn,
    // articulate a limb, or shape a garment without changing the topology.
    fn loft(&mut self, rings: &[Ring], sides: usize, color: u32) {
        self.loft_rings(rings, sides, color, true);
    }

    fn shell(&mut self, rings: &[Ring], sides: usize, color: u32) {
        self.loft_rings(rings, sides, color, false);
    }

    fn loft_rings(&mut self, rings: &[Ring], sides: usize, color: u32, caps: bool) {
        let point = |ring: Ring, i: usize| {
            let (centre, radius) = ring;
            let (s, c) = (i as f32 * TAU / sides as f32).sin_cos();
            [
                centre[0] + radius[0] * c,
                centre[1],
                centre[2] + radius[1] * s,
            ]
        };
        for (j, pair) in rings.windows(2).enumerate() {
            for i in 0..sides {
                let shade = 0.84 + ((i * 13 + j * 7) % 9) as f32 * 0.025;
                self.face(
                    &[
                        point(pair[0], i),
                        point(pair[1], i),
                        point(pair[1], i + 1),
                        point(pair[0], i + 1),
                    ],
                    color,
                    shade,
                );
            }
        }
        if !caps {
            return;
        }
        for (ring, top) in [(rings[0], false), (rings[rings.len() - 1], true)] {
            let mut cap: Vec<_> = (0..sides).map(|i| point(ring, i)).collect();
            if top {
                cap.reverse();
            }
            self.face(&cap, color, if top { 1.12 } else { 0.68 });
        }
    }

    fn rock(&mut self, centre: Vec3, extent: Vec3, sides: usize, color: u32) {
        let [x, y, z] = centre;
        let [rx, ry, rz] = extent;
        self.loft(
            &[
                ([x, y - ry, z], [rx * 0.50, rz * 0.50]),
                ([x - rx * 0.05, y + ry * 0.02, z], [rx, rz]),
                ([x + rx * 0.10, y + ry, z], [rx * 0.51, rz * 0.64]),
            ],
            sides,
            color,
        );
    }

    fn part(&mut self, segment: Segment) {
        self.segment = segment;
    }

    // A shallow chased plate on either side of the body. The outline is
    // supplied in the YZ plane and the raised centre gives a clear specular
    // ridge. A narrow bevel exposes a separate enamel or copper trim.
    fn plate(
        &mut self,
        x: f32,
        center: [f32; 2],
        outline: &[[f32; 2]],
        relief: f32,
        color: u32,
        rim: u32,
    ) {
        let direction = if x < 0. { -1. } else { 1. };
        let pt = |p: [f32; 2], inset: f32, depth: f32| {
            [
                x + direction * depth,
                center[0] + p[0] * inset,
                center[1] + p[1] * inset,
            ]
        };
        let midpoint = [x + relief * direction, center[0], center[1]];
        for j in 0..outline.len() {
            let l = outline[j];
            let r = outline[(j + 1) % outline.len()];
            let [a, b, c, d] = [
                pt(l, 1., 0.),
                pt(r, 1., 0.),
                pt(r, 0.83, relief * 0.26),
                pt(l, 0.83, relief * 0.26),
            ];
            let winding = if direction > 0. {
                [a, b, c, d]
            } else {
                [d, c, b, a]
            };
            self.face(&winding, rim, 0.88 + (j % 3) as f32 * 0.07);
            let face = if direction > 0. {
                [d, c, midpoint]
            } else {
                [midpoint, c, d]
            };
            self.face(&face, color, 0.84 + (j % 3) as f32 * 0.10);
        }
    }

    fn strap(&mut self, center: Vec3, radii: [f32; 2], height: f32, color: u32) {
        let [x, y, z] = center;
        self.shell(
            &[
                ([x, y - height * 0.5, z], radii),
                ([x, y + height * 0.5, z], radii),
            ],
            7,
            color,
        );
    }

    // A carved circular sun medallion facing +X, with a ring of gold rays.
    fn sun(&mut self, centre: Vec3, radius: f32, color: u32) {
        let [x, y, z] = centre;
        for i in 0..12 {
            let (s, c) = (i as f32 * TAU / 12.0).sin_cos();
            let (ns, nc) = ((i + 1) as f32 * TAU / 12.0).sin_cos();
            let p = |r: f32, a: f32, b: f32| [x, y + radius * r * a, z + radius * r * b];
            self.face(
                &[p(0.6, c, s), p(1.0, c, s), p(1.0, nc, ns), p(0.6, nc, ns)],
                color,
                0.9 + (i % 2) as f32 * 0.17,
            );
            if i % 2 == 0 {
                self.face(&[p(0.22, c, s), p(0.47, c, s), p(0.47, nc, ns)], GOLD, 1.0);
            }
        }
    }
}

pub(crate) fn adventurer(accent: u32) -> Actor {
    let mut a = Actor::default();
    let hex = [
        [0.15, 0.],
        [0.08, 0.085],
        [-0.10, 0.074],
        [-0.19, 0.],
        [-0.10, -0.074],
        [0.08, -0.085],
    ];

    // Each boot and greave is attached to its shin joint. The divided cloth
    // tassets and knee plates preserve the leg silhouette beneath the cloak.
    for side in [-1., 1.] {
        let z = side * 0.145;
        a.part(if side < 0. {
            Segment::LeftThigh
        } else {
            Segment::RightThigh
        });
        a.shell(
            &[
                ([-0.012, 0.48, z], [0.103, 0.100]),
                ([-0.018, 0.67, z * 0.91], [0.118, 0.115]),
                ([0., 0.79, z * 0.82], [0.115, 0.112]),
            ],
            7,
            DARK,
        );
        // Blue textile gusset with a bronze-edged outer thigh shield.
        a.plate(
            0.101,
            [0.63, z],
            &[
                [0.112, 0.],
                [0.072, 0.083],
                [-0.087, 0.066],
                [-0.124, 0.],
                [-0.087, -0.066],
                [0.072, -0.083],
            ],
            0.026,
            ARMOR,
            BRASS,
        );

        a.part(if side < 0. {
            Segment::LeftBoot
        } else {
            Segment::RightBoot
        });
        a.loft(
            &[
                ([0.045, 0., z], [0.167, 0.114]),
                ([0.052, 0.104, z], [0.153, 0.106]),
                ([-0.017, 0.29, z], [0.090, 0.088]),
            ],
            8,
            LEATHER,
        );
        a.shell(
            &[
                ([0.012, 0.15, z], [0.112, 0.095]),
                ([0.020, 0.49, z], [0.107, 0.097]),
            ],
            7,
            0x354a53,
        );
        a.strap([0.014, 0.166, z], [0.121, 0.104], 0.032, LINEN);
        a.strap([-0.008, 0.229, z], [0.104, 0.096], 0.028, LEATHER);
        a.strap([0.008, 0.423, z], [0.112, 0.107], 0.022, BRASS);
        // Broad articulated shin plate, highlighted rib and reinforced toe.
        a.plate(0.096, [0.298, z], &hex, 0.041, TEAL, EDGE);
        a.rock([0.088, 0.49, z], [0.068, 0.070, 0.096], 6, BRASS);
        a.plate(
            0.182,
            [0.071, z],
            &[
                [0.043, 0.],
                [0.023, 0.079],
                [-0.029, 0.077],
                [-0.039, 0.],
                [-0.029, -0.077],
                [0.023, -0.079],
            ],
            0.026,
            ARMOR,
            BRASS,
        );
        // Removable steel runners lock underneath the reinforced boot.
        // Their dedicated joint tags collapse the geometry off the ice.
        a.part(if side < 0. {
            Segment::LeftSkate
        } else {
            Segment::RightSkate
        });
        let runner = [
            [-0.118, -0.017],
            [-0.095, -0.048],
            [0.163, -0.052],
            [0.205, -0.032],
            [0.209, -0.010],
        ];
        for k in [-1., 1.] {
            let points: Vec<_> = runner.iter().map(|p| [p[0], p[1], z + k * 0.009]).collect();
            a.finished_face(
                &points,
                0xb8d8dd,
                if k > 0. { 1.06 } else { 0.82 },
                Finish::Steel,
            );
        }
        for pair in runner.windows(2) {
            a.finished_face(
                &[
                    [pair[0][0], pair[0][1], z - 0.009],
                    [pair[1][0], pair[1][1], z - 0.009],
                    [pair[1][0], pair[1][1], z + 0.009],
                    [pair[0][0], pair[0][1], z + 0.009],
                ],
                0x8fa9b4,
                1.,
                Finish::Steel,
            );
        }
        for x in [-0.066, 0.116] {
            a.loft(
                &[
                    ([x, -0.032, z], [0.023, 0.018]),
                    ([x, 0.011, z], [0.036, 0.048]),
                ],
                5,
                DARK,
            );
        }
    }

    // A fitted doublet underneath the breastplate. Overlapping waist lames
    // and the high gorget define the silhouette without hiding the joints.
    a.part(Segment::Torso);
    a.shell(
        &[
            ([0., 0.72, 0.], [0.170, 0.226]),
            ([-0.015, 0.94, 0.], [0.174, 0.208]),
            ([0., 1.20, 0.], [0.214, 0.284]),
            ([-0.014, 1.36, 0.], [0.147, 0.190]),
        ],
        9,
        CLOTH,
    );
    let chest = [
        [0.177, 0.],
        [0.126, 0.205],
        [-0.045, 0.190],
        [-0.168, 0.082],
        [-0.168, -0.082],
        [-0.045, -0.190],
        [0.126, -0.205],
    ];
    a.plate(0.173, [1.16, 0.], &chest, 0.065, ARMOR, GOLD);
    a.sun([0.244, 1.178, 0.], 0.066, GOLD);
    a.plate(-0.166, [1.17, 0.], &chest, 0.041, TEAL, BRASS);
    for (y, rx, rz) in [(0.995, 0.178, 0.207), (0.912, 0.174, 0.205)] {
        a.shell(
            &[
                ([0.0, y - 0.039, 0.], [rx, rz]),
                ([0.014, y + 0.039, 0.], [rx + 0.014, rz + 0.012]),
            ],
            8,
            ARMOR,
        );
    }
    a.strap([0., 0.829, 0.], [0.199, 0.239], 0.080, LEATHER);
    a.plate(
        0.207,
        [0.827, 0.],
        &[
            [0.048, 0.],
            [0.030, 0.061],
            [-0.030, 0.061],
            [-0.048, 0.],
            [-0.030, -0.061],
            [0.030, -0.061],
        ],
        0.041,
        TEAL,
        GOLD,
    );
    a.strap([-0.005, 1.375, 0.], [0.160, 0.180], 0.065, BRASS);

    // A diagonal warm silk sash, pinned at the shoulder and gathered under
    // the opposite side of the belt. The colored face and narrow trim stay
    // readable at the normal chase-camera distance.
    a.face(
        &[
            [0.185, 1.36, -0.166],
            [0.239, 1.24, -0.084],
            [0.235, 0.876, 0.159],
            [0.198, 0.84, 0.103],
            [0.232, 1.13, -0.019],
            [0.193, 1.34, -0.227],
        ],
        RUBY,
        1.,
    );
    a.face(
        &[
            [0.190, 1.34, -0.227],
            [0.232, 1.13, -0.019],
            [0.198, 0.84, 0.103],
            [0.202, 0.85, 0.114],
            [0.235, 1.13, -0.007],
            [0.194, 1.34, -0.215],
        ],
        GOLD,
        0.95,
    );
    for side in [-1., 1.] {
        a.part(if side < 0. {
            Segment::LeftSash
        } else {
            Segment::RightSash
        });
        let z = side * 0.185;
        // Split tassets with a downward-pointed enamel panel. Leave the
        // front centre open to expose the stride and the wrapped boots.
        let points = [
            [0.174, 0.80, z - side * 0.093],
            [0.115, 0.80, z + side * 0.095],
            [0.114, 0.48, z + side * 0.111],
            [0.144, 0.445, z],
            [0.201, 0.56, z - side * 0.070],
        ];
        a.face(&points, ARMOR, 0.91);
        a.face(
            &[
                points[1],
                points[2],
                points[3],
                [0.148, 0.48, z],
                [0.121, 0.512, z + side * 0.085],
            ],
            GOLD,
            0.92,
        );
        a.face(
            &[
                [0.183, 0.70, z - side * 0.055],
                [0.145, 0.67, z + side * 0.061],
                [0.149, 0.532, z + side * 0.036],
            ],
            TEAL,
            1.1,
        );
    }

    // Distinct shoulder, elbow, forearm and hand volumes. The sword arm
    // reaches forward and outward from a relaxed elbow.
    for side in [-1., 1.] {
        let shoulder = side * 0.287;
        a.part(if side < 0. {
            Segment::LeftArm
        } else {
            Segment::RightArm
        });
        a.shell(
            &[
                ([0.059, 1.015, side * 0.35], [0.082, 0.079]),
                ([-0.004, 1.17, side * 0.328], [0.105, 0.100]),
                ([-0.027, 1.30, shoulder], [0.126, 0.125]),
            ],
            7,
            DARK,
        );
        a.shell(
            &[
                ([-0.018, 1.216, side * 0.347], [0.124, 0.119]),
                ([-0.025, 1.294, side * 0.328], [0.166, 0.155]),
                ([-0.01, 1.36, side * 0.294], [0.107, 0.108]),
            ],
            8,
            BRASS,
        );
        a.shell(
            &[
                ([0.014, 1.275, side * 0.345], [0.145, 0.139]),
                ([-0.012, 1.333, side * 0.310], [0.134, 0.129]),
                ([-0.022, 1.385, side * 0.278], [0.074, 0.076]),
            ],
            8,
            ARMOR,
        );
        // Copper spaulder rivet and a contrasting shoulder ridge.
        a.plate(
            0.152,
            [1.303, side * 0.332],
            &[[0.048, 0.], [0., 0.052], [-0.048, 0.], [0., -0.052]],
            0.018,
            TEAL,
            GOLD,
        );
        a.part(if side < 0. {
            Segment::LeftHand
        } else {
            Segment::RightHand
        });
        let x = if side > 0. { 0.222 } else { 0.143 };
        let z = side * 0.332;
        a.shell(
            &[
                ([x, 0.914, z], [0.076, 0.074]),
                ([x - 0.042, 1.00, side * 0.361], [0.099, 0.093]),
                ([0.075, 1.10, side * 0.355], [0.098, 0.088]),
            ],
            7,
            ARMOR,
        );
        a.strap([x - 0.016, 0.976, z], [0.097, 0.090], 0.026, BRASS);
        a.plate(
            x + 0.066,
            [1.032, z],
            &[
                [0.055, 0.],
                [0.013, 0.065],
                [-0.042, 0.055],
                [-0.047, 0.],
                [-0.042, -0.055],
                [0.013, -0.065],
            ],
            0.023,
            TEAL,
            EDGE,
        );
        a.rock([x + 0.018, 0.893, z], [0.078, 0.084, 0.078], 6, LEATHER);
        a.strap([x + 0.012, 0.922, z], [0.078, 0.080], 0.026, LINEN);
    }

    // The rear profile is a full travel cloak from the shoulder yoke, with
    // open sides, long broad folds and a copper-lined divided hem.
    a.part(Segment::Cloak);
    let columns = 8;
    let at = |j: usize, row: usize| {
        let t = j as f32 / columns as f32;
        let angle = TAU * (0.19 + 0.62 * t);
        let (s, c) = angle.sin_cos();
        let fold = if j.is_multiple_of(2) { 1. } else { 0.89 };
        let (radius, wide, x, y) = match row {
            0 => (0.22, 0.260, -0.028, 1.32),
            1 => (0.27, 0.290, -0.056, 0.92),
            2 => (0.36, 0.315, -0.072, 0.57),
            _ => (
                0.42,
                0.342,
                -0.132,
                0.27 + 0.12 * (t - 0.5).abs() + if j == 4 { 0.13 } else { 0. },
            ),
        };
        [x + c * radius * fold, y, wide * s * fold]
    };
    for j in 0..columns {
        for row in 0..3 {
            let points = [
                at(j, row + 1),
                at(j, row),
                at(j + 1, row),
                at(j + 1, row + 1),
            ];
            a.face(
                &points,
                if j == 3 || j == 4 { 0x245780 } else { CLOTH },
                if j.is_multiple_of(2) { 1.18 } else { 0.83 },
            );
        }
        let low = at(j, 3);
        let next = at(j + 1, 3);
        let raised = |mut p: Vec3| {
            p[1] += 0.044;
            p
        };
        a.face(&[low, raised(low), raised(next), next], COPPER, 0.92);
        // Nested thin gold stitch follows the angular hem.
        a.face(
            &[
                raised(low),
                [low[0] - 0.001, low[1] + 0.058, low[2]],
                [next[0] - 0.001, next[1] + 0.058, next[2]],
                raised(next),
            ],
            GOLD,
            0.89,
        );
    }
    // The rear shoulder yoke has one flowing gold sun-and-ray motif,
    // placed flush with the fabric rather than a protruding backpack.
    let badge = [-0.350, 0.97, 0.0];
    a.plate(
        badge[0],
        [badge[1], badge[2]],
        &[
            [0.087, 0.],
            [0.043, 0.062],
            [-0.048, 0.052],
            [-0.090, 0.],
            [-0.048, -0.052],
            [0.043, -0.062],
        ],
        0.014,
        TEAL,
        BRASS,
    );
    for side in [-1., 1.] {
        for k in 0..3 {
            let y = 0.96 - k as f32 * 0.055;
            a.face(
                &[
                    [-0.364 - k as f32 * 0.014, y, side * 0.02],
                    [-0.358 - k as f32 * 0.014, y + 0.035, side * 0.095],
                    [-0.367 - k as f32 * 0.014, y + 0.014, side * 0.14],
                ],
                BRASS,
                0.96,
            );
        }
    }

    // Helmet: faceted blue steel, a raised central sun fin, copper brow
    // and articulated lower visor. The bright eye slit makes orientation
    // legible in combat without using a featureless dark hood.
    a.part(Segment::Torso);
    a.loft(
        &[
            ([-0.020, 1.423, 0.], [0.151, 0.143]),
            ([-0.018, 1.493, 0.], [0.194, 0.178]),
            ([-0.022, 1.630, 0.], [0.216, 0.186]),
            ([-0.031, 1.742, 0.], [0.144, 0.131]),
            ([-0.050, 1.776, 0.], [0.052, 0.049]),
        ],
        10,
        ARMOR,
    );
    a.shell(
        &[
            ([-0.025, 1.602, 0.], [0.218, 0.191]),
            ([-0.027, 1.638, 0.], [0.213, 0.188]),
        ],
        10,
        BRASS,
    );
    // V-shaped visor on the front. Its turquoise bridge separates the
    // two eye apertures; the lower mask is capped with a gold bevel.
    a.plate(
        0.166,
        [1.529, 0.],
        &[
            [0.061, 0.],
            [0.047, 0.135],
            [-0.049, 0.110],
            [-0.083, 0.042],
            [-0.083, -0.042],
            [-0.049, -0.110],
            [0.047, -0.135],
        ],
        0.052,
        TEAL,
        BRASS,
    );
    a.face(
        &[
            [0.214, 1.612, -0.127],
            [0.232, 1.590, -0.035],
            [0.225, 1.575, 0.035],
            [0.214, 1.612, 0.127],
            [0.205, 1.643, 0.118],
            [0.213, 1.633, -0.118],
        ],
        DARK,
        1.,
    );
    for side in [-1., 1.] {
        a.face(
            &[
                [0.219, 1.620, side * 0.111],
                [0.237, 1.603, side * 0.032],
                [0.236, 1.591, side * 0.027],
                [0.219, 1.605, side * 0.115],
            ],
            EYE,
            0.91,
        );
        // Copper cheek guards and narrow temple grooves.
        a.rock(
            [0.069, 1.538, side * 0.166],
            [0.104, 0.080, 0.039],
            5,
            BRASS,
        );
        a.face(
            &[
                [0.108, 1.595, side * 0.199],
                [-0.057, 1.662, side * 0.170],
                [-0.106, 1.708, side * 0.131],
                [0.043, 1.61, side * 0.196],
            ],
            EDGE,
            0.95,
        );
        a.face(
            &[
                [0.226, 1.53, side * 0.035],
                [0.218, 1.49, side * 0.063],
                [0.209, 1.51, side * 0.078],
                [0.219, 1.548, side * 0.05],
            ],
            DARK,
            0.86,
        );
    }
    a.face(
        &[
            [-0.171, 1.689, -0.025],
            [-0.140, 1.778, -0.023],
            [-0.037, 1.800, -0.021],
            [0.095, 1.765, -0.018],
            [0.155, 1.693, -0.024],
        ],
        GOLD,
        0.96,
    );
    a.face(
        &[
            [0.155, 1.693, 0.024],
            [0.095, 1.765, 0.018],
            [-0.037, 1.800, 0.021],
            [-0.140, 1.778, 0.023],
            [-0.171, 1.689, 0.025],
        ],
        BRASS,
        1.13,
    );
    a.face(
        &[
            [-0.14, 1.778, 0.023],
            [-0.037, 1.8, 0.021],
            [-0.037, 1.8, -0.021],
            [-0.14, 1.778, -0.023],
        ],
        EDGE,
        1.05,
    );
    // Accent chosen by the character appearance retains its colored pin.
    a.plate(
        0.172,
        [1.680, 0.],
        &[[0.037, 0.], [0., 0.029], [-0.037, 0.], [0., -0.029]],
        0.022,
        accent,
        GOLD,
    );
    a
}

/// The equipped sunward blade, longitudinal axis +X and grip centred at
/// x = -0.46. The reach remains identical to the combat presentation.
pub(crate) fn sword() -> Actor {
    weapon(false)
}

/// The same blade and hilt with a camera-facing articulated grip and bracer.
pub(crate) fn view_sword() -> Actor {
    weapon(true)
}

fn weapon(first_person: bool) -> Actor {
    let mut a = Actor::default();
    a.part(Segment::Sword);
    a.loft(
        &[
            ([0., -0.66, 0.], [0.047, 0.041]),
            ([0., -0.58, 0.], [0.061, 0.054]),
            ([0., -0.28, 0.], [0.052, 0.045]),
        ],
        8,
        LEATHER,
    );
    for i in 0..7 {
        a.strap(
            [0., -0.60 + i as f32 * 0.047, 0.],
            [0.062 - i as f32 * 0.0012, 0.055 - i as f32 * 0.001],
            0.018,
            LINEN,
        );
    }
    a.rock([0., -0.675, 0.], [0.083, 0.076, 0.076], 8, BRASS);
    a.plate(
        0.079,
        [-0.675, 0.],
        &[[0.040, 0.], [0., 0.034], [-0.040, 0.], [0., -0.034]],
        0.010,
        JEWEL,
        GOLD,
    );
    a.loft(
        &[
            ([0., -0.32, 0.], [0.102, 0.062]),
            ([0., -0.28, 0.], [0.215, 0.086]),
            ([0., -0.225, 0.], [0.14, 0.062]),
        ],
        8,
        BRASS,
    );
    for side in [-1., 1.] {
        // Quillons are swept forward with contrasting recessed copper.
        a.loft(
            &[
                ([side * 0.135, -0.302, 0.], [0.075, 0.043]),
                ([side * 0.207, -0.25, 0.], [0.041, 0.038]),
                ([side * 0.252, -0.20, 0.], [0.016, 0.022]),
                ([side * 0.242, -0.167, 0.], [0.008, 0.012]),
            ],
            6,
            GOLD,
        );
        a.rock([0., -0.265, side * 0.070], [0.063, 0.043, 0.034], 6, TEAL);
        a.rock([0., -0.264, side * 0.092], [0.044, 0.031, 0.020], 6, JEWEL);
    }

    // Each cross section has cutting bevels, broad polished faces, fuller
    // shoulders and a narrow recessed channel. Both blade sides match.
    const PROFILE: [[f32; 2]; 14] = [
        [-1., 0.],
        [-0.74, 0.70],
        [-0.23, 1.],
        [-0.13, 0.58],
        [0.13, 0.58],
        [0.23, 1.],
        [0.74, 0.70],
        [1., 0.],
        [0.74, -0.70],
        [0.23, -1.],
        [0.13, -0.58],
        [-0.13, -0.58],
        [-0.23, -1.],
        [-0.74, -0.70],
    ];
    let rings = [
        (-0.22, 0.083, 0.037),
        (-0.11, 0.124, 0.036),
        (0.18, 0.116, 0.031),
        (0.46, 0.100, 0.025),
        (0.65, 0.063, 0.017),
    ];
    let point = |r: (f32, f32, f32), i: usize| {
        let [x, z] = PROFILE[i % PROFILE.len()];
        [x * r.1, r.0, z * r.2]
    };
    let optical = |i: usize| match i % 7 {
        0 | 6 => (0xe1eef3, Finish::Edge),
        1 | 5 => (0x94b5cd, Finish::Steel),
        2 | 4 => (0x407e99, Finish::Steel),
        _ => (0x254b65, Finish::Fuller),
    };
    for pair in rings.windows(2) {
        for i in 0..PROFILE.len() {
            let (color, finish) = optical(i);
            a.finished_face(
                &[
                    point(pair[0], i),
                    point(pair[1], i),
                    point(pair[1], i + 1),
                    point(pair[0], i + 1),
                ],
                color,
                1.,
                finish,
            );
        }
    }
    for i in 0..PROFILE.len() {
        let (color, finish) = optical(i);
        a.finished_face(
            &[point(rings[4], i), [0., 0.8, 0.], point(rings[4], i + 1)],
            color,
            1.,
            finish,
        );
    }
    // Gilded sun inlays are attached to the centre of the recessed fuller.
    for side in [-1., 1.] {
        for j in 0..3 {
            let y = -0.04 + j as f32 * 0.094;
            let z = side * (0.022 - j as f32 * 0.0016);
            a.face(
                &[
                    [0., y + 0.031, z],
                    [0.012, y, z],
                    [0., y - 0.031, z],
                    [-0.012, y, z],
                ],
                GOLD,
                1.,
            );
        }
        a.face(
            &[
                [-0.027, -0.21, side * 0.032],
                [-0.026, -0.135, side * 0.036],
                [0., -0.107, side * 0.023],
                [0.026, -0.135, side * 0.036],
                [0.027, -0.21, side * 0.032],
                [0., -0.182, side * 0.023],
            ],
            BRASS,
            1.,
        );
    }
    if first_person {
        // The visible right hand surrounds the leather grip in the same
        // wrist space. Its vambrace recedes into the lower screen corner.
        a.rock([0., -0.471, 0.025], [0.114, 0.128, 0.110], 8, LEATHER);
        for j in 0..4 {
            let y = -0.56 + j as f32 * 0.053;
            a.rock([-0.075, y, -0.016], [0.042, 0.027, 0.060], 6, CLOTH);
            a.rock([-0.095, y, 0.021], [0.031, 0.022, 0.048], 5, BRASS);
        }
        a.rock([0.084, -0.435, 0.045], [0.056, 0.087, 0.048], 6, LEATHER);
        a.plate(
            0.093,
            [-0.473, 0.045],
            &[
                [0.10, 0.],
                [0.063, 0.079],
                [-0.070, 0.071],
                [-0.108, 0.],
                [-0.070, -0.071],
                [0.063, -0.079],
            ],
            0.027,
            ARMOR,
            BRASS,
        );
        a.plate(
            0.123,
            [-0.471, 0.045],
            &[[0.038, 0.], [0., 0.032], [-0.038, 0.], [0., -0.032]],
            0.012,
            JEWEL,
            GOLD,
        );
        a.loft(
            &[
                ([0.02, -1.05, 0.16], [0.132, 0.129]),
                ([0.02, -0.90, 0.126], [0.120, 0.118]),
                ([0.015, -0.68, 0.061], [0.088, 0.086]),
                ([0., -0.595, 0.026], [0.093, 0.093]),
            ],
            8,
            ARMOR,
        );
        for (y, z, r) in [
            (-0.94, 0.14, 0.126),
            (-0.69, 0.065, 0.097),
            (-0.60, 0.029, 0.097),
        ] {
            a.strap([0.015, y, z], [r, r * 0.95], 0.033, BRASS);
        }
    }
    // Initial wrist roll displays both bevel and fuller in the world pose.
    for p in a.positions.as_chunks_mut::<3>().0 {
        *p = [p[1], -0.76 * p[0] + 0.65 * p[2], 0.65 * p[0] + 0.76 * p[2]];
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blade_keeps_the_original_swing_reach() {
        let a = sword();
        assert_eq!(a.positions.len(), a.colors.len());
        assert_eq!(a.positions.len() / 3, a.uv.len() / 2);
        assert!(a
            .uv
            .as_chunks::<2>()
            .0
            .iter()
            .all(|p| p[0] == -(Segment::Sword as u8 as f32) && (0. ..=7.).contains(&p[1])));
        let reach = a
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[0] + 0.8)
            .fold(0_f32, f32::max);
        assert!((reach - 1.6).abs() < 1e-6);
    }

    #[test]
    fn eye_view_uses_the_equipped_blade_and_adds_a_forearm() {
        let equipped = sword();
        let view = view_sword();
        assert_eq!(
            &view.positions[..equipped.positions.len()],
            equipped.positions
        );
        assert_eq!(&view.colors[..equipped.colors.len()], equipped.colors);
        assert_eq!(&view.uv[..equipped.uv.len()], equipped.uv);
        assert_eq!(&view.indices[..equipped.indices.len()], equipped.indices);
        assert!(view.positions.len() > equipped.positions.len());
        assert!(view.indices.len() / 3 < 1200);
        for finish in [
            Finish::Steel,
            Finish::Edge,
            Finish::Fuller,
            Finish::Gem,
            Finish::Bronze,
        ] {
            assert!(equipped
                .uv
                .as_chunks::<2>()
                .0
                .iter()
                .any(|p| p[1] == finish as u8 as f32));
        }
        assert!(view
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0] < -0.90));
    }

    #[test]
    fn adventurer_has_two_jointed_steel_skate_runners() {
        let actor = adventurer(GOLD);
        for part in [Segment::LeftSkate, Segment::RightSkate] {
            let tagged: Vec<_> = actor
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(actor.uv.as_chunks::<2>().0)
                .filter(|(_, uv)| uv[0] == -(part as u8 as f32))
                .collect();
            assert!(tagged
                .iter()
                .any(|(p, uv)| p[1] < -0.04 && uv[1] == Finish::Steel as u8 as f32));
        }
    }
    #[test]
    fn adventurer_has_a_foot_origin_and_bounded_geometry() {
        let a = adventurer(GOLD);
        assert_eq!(a.positions.len(), a.colors.len());
        assert_eq!(a.positions.len() / 3, a.uv.len() / 2);
        assert!(a.positions.iter().all(|p| p.is_finite()));
        assert!(a
            .uv
            .as_chunks::<2>()
            .0
            .iter()
            .all(|p| p[0] < 0. && (0. ..=7.).contains(&p[1])));
        for tri in a.indices.as_chunks::<3>().0 {
            let tags = tri.map(|i| a.uv[i as usize * 2]);
            assert_eq!(tags[0], tags[1]);
            assert_eq!(tags[0], tags[2]);
        }
        assert!(a.indices.len() / 3 <= 1500);
        assert!(a
            .indices
            .iter()
            .all(|&i| (i as usize) < a.positions.len() / 3));
        let (low, high) = a
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(a.uv.as_chunks::<2>().0)
            .filter(|(_, uv)| uv[0] > -(Segment::LeftSkate as u8 as f32))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), (p, _)| {
                (min.min(p[1]), max.max(p[1]))
            });
        assert!(low.abs() < 1e-6);
        assert!(high <= 1.81 && high > 1.62);
        assert!(a.colors.iter().all(|c| (0.0..=1.0).contains(c)));
    }
}
