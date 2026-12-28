//! Shared topology for flowering grass. Attach the local origin to the
//! stem tip and orient +Y along its final tangent. Narrow ascending panicles,
//! spreading oat branches and close-set rye spikelets share one index list,
//! and so do the small flowers of a meadow: a branch is a petal there, a
//! cushion of stamens or one of the twelve faces of a head of clover.
use glam::Vec3;
use std::f32::consts::FRAC_PI_2;

/// The order also defines the flower table used by the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Rye,
    Fescue,
    Oat,
    Buttercup,
    Daisy,
    Clover,
    Poppy,
    Cornflower,
}

impl Form {
    pub const GRASSES: [Self; 3] = [Self::Rye, Self::Fescue, Self::Oat];
    pub const ALL: [Self; 8] = [
        Self::Rye,
        Self::Fescue,
        Self::Oat,
        Self::Buttercup,
        Self::Daisy,
        Self::Clover,
        Self::Poppy,
        Self::Cornflower,
    ];
}

const BRANCHES: usize = 12;
/// How bright the corners of a petal are, from its claw to its rim.
const PETAL: [f32; 9] = [0.62, 0.62, 0.8, 0.8, 0.94, 1.02, 0.94, 1.06, 1.06];

#[derive(Default)]
pub struct Spike {
    /// Position in metres with the stem at the origin.
    pub positions: Vec<f32>,
    /// Brightness and progress along the spike. A negative brightness has the
    /// colour of a flower's heart. Negative progress marks the four vertices
    /// of the loose husk, carried by the wind.
    pub traits: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Spike {
    fn vertex(&mut self, p: Vec3, light: f32) -> u32 {
        let index = self.positions.len() / 3;
        self.positions.extend(p.to_array());
        self.traits.extend([light, (p.y * 7.7).clamp(0., 1.)]);
        index as u32
    }

    /// Two corners at the foot, two at the neck, then a side, the ridge, the
    /// other side, the tip and an awn. The five from neck to tip go round the
    /// ridge.
    fn branch(&mut self, corners: [Vec3; 9], lights: [f32; 9]) {
        let mut at = [0; 9];
        for (k, i) in at.iter_mut().enumerate() {
            *i = self.vertex(corners[k], lights[k]);
        }
        let [stem, heel, left, right, a, ridge, b, point, awn] = at;
        self.indices.extend([
            stem, heel, left, left, heel, right, left, a, ridge, left, right, ridge, right, ridge,
            b, a, point, ridge, ridge, point, b, ridge, awn, point,
        ]);
    }

    /// The central axis has crossed faces so it survives edge-on views.
    fn axis(&mut self, height: f32) {
        for side in [Vec3::X, Vec3::Z] {
            let a = self.vertex(-side * 0.0018, 0.57);
            let b = self.vertex(side * 0.0018, 0.81);
            let c = self.vertex(Vec3::Y * height - side * 0.0011, 0.85);
            let d = self.vertex(Vec3::Y * height + side * 0.0011, 0.98);
            self.indices.extend([a, b, c, b, c, d]);
        }
    }

    pub fn grow(form: Form) -> Self {
        let mut spike = Self::default();
        match form {
            Form::Rye | Form::Fescue | Form::Oat => spike.ear(form),
            Form::Buttercup => {
                spike.axis(0.002);
                for i in 0..10 {
                    // Two make one broad petal with a notch in its rim.
                    let turn = (i / 2) as f32 * 1.2566 + if i % 2 == 0 { -0.27 } else { 0.27 };
                    spike.petal(turn, [0.0135, 0.0062], [0.0012, 0.0055 + 0.0004 * i as f32]);
                }
                for turn in [0., 0.6] {
                    spike.cushion(turn, 0.0036, 0.0022);
                }
            }
            Form::Daisy => {
                spike.axis(0.002);
                for i in 0..11 {
                    let droop = 0.0022 * (i as f32 * 2.7).sin();
                    spike.petal(i as f32 * 0.5712, [0.0225, 0.0052], [0.002, 0.0025 + droop]);
                }
                spike.cushion(0., 0.0078, 0.0036);
            }
            Form::Clover => {
                spike.axis(0.006);
                spike.ball(0.0115);
            }
            Form::Poppy => {
                spike.axis(0.002);
                for i in 0..8 {
                    // Four broad petals overlap in a bowl, two inside the others.
                    let turn = (i / 2) as f32 * FRAC_PI_2 + if i % 2 == 0 { -0.36 } else { 0.36 };
                    let inner = (i / 2) % 2;
                    let high = 0.013 + 0.005 * inner as f32 + 0.002 * (i as f32 * 2.7).sin();
                    spike.petal(turn, [0.034 - 0.004 * inner as f32, 0.0165], [0.001, high]);
                }
                for turn in 0..4 {
                    // The black blotch, and the capsule on it.
                    let raised = if turn == 0 { 0.011 } else { 0.0045 };
                    spike.cushion(turn as f32 * 0.3, 0.0095 - 0.4 * raised, raised);
                }
            }
            Form::Cornflower => {
                spike.axis(0.002);
                for i in 0..9 {
                    // Loose trumpets, each at an angle of its own.
                    let sway = (i as f32 * 2.7).sin();
                    let long = 0.0165 + 0.002 * sway;
                    spike.petal(
                        i as f32 * 0.698,
                        [long, 0.005],
                        [0.003, 0.009 + 0.003 * sway],
                    );
                }
                for turn in 0..3 {
                    spike.cushion(turn as f32 * 0.42, 0.0062, 0.005 + 0.002 * turn as f32);
                }
            }
        }
        spike.husk();
        spike
    }

    /// One petal of this length and half width, from height to height.
    fn petal(&mut self, turn: f32, [long, broad]: [f32; 2], [low, high]: [f32; 2]) {
        let (s, c) = turn.sin_cos();
        let (out, side) = (Vec3::new(c, 0., s), Vec3::new(-s, 0., c));
        let at = |t: f32, across: f32| {
            out * (0.0015 + long * t) + side * (broad * across) + Vec3::Y * (low + (high - low) * t)
        };
        self.branch(
            [
                at(0., -0.16),
                at(0., 0.16),
                at(0.3, -0.62),
                at(0.3, 0.62),
                at(0.7, -1.),
                at(0.66, 0.) - Vec3::Y * 0.0009,
                at(0.7, 1.),
                at(1., -0.34),
                at(0.97, 0.42),
            ],
            PETAL,
        );
    }

    /// The raised heart of a flower.
    fn cushion(&mut self, turn: f32, radius: f32, high: f32) {
        self.face(Vec3::Y * high, turn, [radius, high * 0.75], -1.);
    }

    /// Twelve faces of five sides close a ball.
    fn ball(&mut self, radius: f32) {
        let golden = (1. + 5f32.sqrt()) / 2.;
        for i in 0..BRANCHES {
            let (a, b) = (
                if i & 1 == 0 { 1. } else { -1. },
                if i & 2 == 0 { golden } else { -golden },
            );
            let way = match i / 4 {
                0 => Vec3::new(0., a, b),
                1 => Vec3::new(a, b, 0.),
                _ => Vec3::new(b, 0., a),
            }
            .normalize();
            // The oldest florets, lowest on the head, fade first.
            let light = 0.86 + 0.24 * way.y;
            self.face(
                way * (radius * 0.78),
                i as f32,
                [radius * 0.62, radius * 0.7],
                light,
            );
        }
        for y in self.positions.iter_mut().skip(1 + 8 * 3).step_by(3) {
            *y += radius * 0.8;
        }
    }

    /// Five corners round a raised middle, this far from the origin.
    fn face(&mut self, middle: Vec3, turn: f32, [radius, raised]: [f32; 2], light: f32) {
        let way = middle.normalize();
        let (u, v) = way.any_orthonormal_pair();
        let corner = |k: f32| {
            let (s, c) = (turn + k * 1.2566).sin_cos();
            middle + (u * c + v * s) * radius
        };
        let deep = |k| middle * 0.3 + (corner(k) - middle) * 0.2;
        self.branch(
            [
                deep(0.),
                deep(4.),
                corner(0.),
                corner(4.),
                corner(1.),
                middle + way * raised,
                corner(3.),
                corner(2.),
                middle + way * (raised * 1.15) + u * (radius * 0.3),
            ],
            [0.4, 0.4, 0.5, 0.5, 0.5, 1.2, 0.5, 0.5, 1.35].map(|v| v * light),
        );
    }

    /// Each branch carries one folded spikelet with a fine terminal awn.
    fn ear(&mut self, form: Form) {
        let (height, turn) = match form {
            Form::Rye => (0.117, std::f32::consts::PI + 0.33),
            Form::Fescue => (0.156, 2.40),
            _ => (0.186, 2.22),
        };
        self.axis(height);
        for i in 0..BRANCHES {
            let t = i as f32 / (BRANCHES - 1) as f32;
            let theta = i as f32 * turn;
            let (s, c) = theta.sin_cos();
            let radial = Vec3::new(c, 0., s);
            let side = Vec3::new(-s, 0., c);
            let size = 0.66 + 0.34 * (1. - (t * 2. - 1.).powi(2));
            let base = Vec3::Y * (0.001 + (height - 0.020) * t);
            let (branch, grain, width, whisker) = match form {
                Form::Rye => (
                    Vec3::Y * 0.003 + radial * 0.001,
                    Vec3::Y * 0.022 + radial * (0.012 - 0.008 * t),
                    0.0035,
                    Vec3::Y * 0.017 + radial * 0.004,
                ),
                Form::Fescue => (
                    Vec3::Y * (0.042 - 0.028 * t) + radial * (0.026 - 0.023 * t),
                    Vec3::Y * 0.033 + radial * 0.009,
                    0.0025,
                    Vec3::Y * 0.042 + radial * 0.007,
                ),
                _ => (
                    Vec3::Y * (0.045 - 0.017 * t) + radial * (0.061 - 0.054 * t),
                    radial * 0.015 - Vec3::Y * 0.032,
                    0.0053,
                    radial * 0.018 - Vec3::Y * 0.012,
                ),
            };
            let neck = base + branch;
            let tip = neck + grain * size;
            let mid = neck.lerp(tip, 0.46);
            let edge = side * width * size;
            // Give the joint a finite width so a grain on a long, open
            // branch still has a visible connection at grazing angles.
            self.branch(
                [
                    base - side * 0.0012,
                    base + side * 0.0012,
                    neck - side * 0.0009,
                    neck + side * 0.0009,
                    mid - edge,
                    mid + radial * width,
                    mid + edge,
                    tip,
                    tip + whisker * size,
                ],
                [0.51, 0.69, 0.82, 0.88, 0.75, 1.08, 0.69, 1., 1.36],
            );
        }
    }

    /// One dry husk can lift from the head. Render it with the same
    /// instance so the flight inherits the parent plant's life cycle.
    fn husk(&mut self) {
        let i = (self.positions.len() / 3) as u32;
        for (point, light) in [
            ([0., 0., 0.], 0.74),
            ([-0.0042, 0.009, 0.001], 0.93),
            ([0.001, 0.026, 0.], 1.24),
            ([0.0042, 0.009, 0.002], 1.1),
        ] {
            self.positions.extend(point);
            self.traits.extend([light, -1.]);
        }
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_index_list_fits_all_heads_without_flat_triangles() {
        let heads = Form::ALL.map(Spike::grow);
        let [rye, fine, oat, flowers @ ..] = &heads;
        for spike in &heads {
            assert_eq!(spike.positions.len() / 3, spike.traits.len() / 2);
            assert_eq!(spike.positions.len(), rye.positions.len());
            assert_eq!(spike.indices, rye.indices);
            assert!(spike.indices.len() / 3 <= 104);
            let point = |i: u32| Vec3::from_slice(&spike.positions[i as usize * 3..]);
            for &[a, b, c] in spike.indices.as_chunks::<3>().0 {
                let area = (point(b) - point(a)).cross(point(c) - point(a)).length();
                assert!(area > 1e-8);
            }
        }
        let extent = |spike: &Spike, axis: usize| {
            spike
                .positions
                .iter()
                .skip(axis)
                .step_by(3)
                .copied()
                .fold(0_f32, f32::max)
        };
        assert!(extent(oat, 0) > 2. * extent(fine, 0));
        assert!(extent(fine, 1) > 1.4 * extent(rye, 1));
        // As wide as the real ones: 2.7, 4.7, 3, 7 and 3.6 cm.
        for (flower, wide) in flowers.iter().zip([0.0135, 0.0235, 0.015, 0.035, 0.018]) {
            assert!((extent(flower, 0) / wide - 1.).abs() < 0.2);
        }
    }
}
