//! Equipment geometry for the first-person and WebGL blades.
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
    Sword = 13,
    FrontLeftLeg,
    FrontRightLeg,
    RearLeftLeg,
    RearRightLeg,
    FrontLeftPaw,
    FrontRightPaw,
    RearLeftPaw,
    RearRightPaw,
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
const TEAL: u32 = 0x359ca3;
const ARMOR: u32 = 0x286788;
const EDGE: u32 = 0x61b8bd;
const CLOTH: u32 = 0x245378;
const LEATHER: u32 = 0x654338;
const LINEN: u32 = 0xb79971;
const COPPER: u32 = 0xba6945;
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
}
