//! Shared topology for flowering grass. Attach the local origin to the
//! stem tip and orient +Y along its final tangent. Narrow ascending panicles,
//! spreading oat branches and close-set rye spikelets share one index list.
use glam::Vec3;

/// The order also defines the flower table used by the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Rye,
    Fescue,
    Oat,
}

impl Form {
    pub const ALL: [Self; 3] = [Self::Rye, Self::Fescue, Self::Oat];
}

#[derive(Default)]
pub struct Spike {
    /// Position in metres with the stem at the origin.
    pub positions: Vec<f32>,
    /// Brightness and progress along the spike. Negative progress marks
    /// the four vertices of the loose husk, carried by the wind.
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

    /// Each branch carries one folded spikelet with a fine terminal awn.
    /// The central axis has crossed faces so it survives edge-on views.
    pub fn grow(form: Form) -> Self {
        let mut spike = Self::default();
        let (height, turn) = match form {
            Form::Rye => (0.117, std::f32::consts::PI + 0.33),
            Form::Fescue => (0.156, 2.40),
            Form::Oat => (0.186, 2.22),
        };
        for side in [Vec3::X, Vec3::Z] {
            let a = spike.vertex(-side * 0.0018, 0.57);
            let b = spike.vertex(side * 0.0018, 0.81);
            let c = spike.vertex(Vec3::Y * height - side * 0.0011, 0.85);
            let d = spike.vertex(Vec3::Y * height + side * 0.0011, 0.98);
            spike.indices.extend([a, b, c, b, c, d]);
        }
        for i in 0..12 {
            let t = i as f32 / 11.;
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
                Form::Oat => (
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
            let stem = spike.vertex(base - side * 0.0012, 0.51);
            let heel = spike.vertex(base + side * 0.0012, 0.69);
            let left = spike.vertex(neck - side * 0.0009, 0.82);
            let right = spike.vertex(neck + side * 0.0009, 0.88);
            let a = spike.vertex(mid - edge, 0.75);
            let ridge = spike.vertex(mid + radial * width, 1.08);
            let b = spike.vertex(mid + edge, 0.69);
            let point = spike.vertex(tip, 1.);
            let awn = spike.vertex(tip + whisker * size, 1.36);
            spike.indices.extend([
                stem, heel, left, left, heel, right, left, a, ridge, left, right, ridge, right,
                ridge, b, a, point, ridge, ridge, point, b, ridge, awn, point,
            ]);
        }
        // One dry husk can lift from the head. Render it with the same
        // instance so the flight inherits the parent plant's life cycle.
        let i = (spike.positions.len() / 3) as u32;
        for (point, light) in [
            ([0., 0., 0.], 0.74),
            ([-0.0042, 0.009, 0.001], 0.93),
            ([0.001, 0.026, 0.], 1.24),
            ([0.0042, 0.009, 0.002], 1.1),
        ] {
            spike.positions.extend(point);
            spike.traits.extend([light, -1.]);
        }
        spike.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        spike
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_index_list_fits_all_heads_without_flat_triangles() {
        let [rye, fine, oat] = Form::ALL.map(Spike::grow);
        for spike in [&rye, &fine, &oat] {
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
        assert!(extent(&oat, 0) > 2. * extent(&fine, 0));
        assert!(extent(&fine, 1) > 1.4 * extent(&rye, 1));
    }
}
