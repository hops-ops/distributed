//! Shared template for a flowering grass culm. Attach the local origin to
//! the stem tip and orient +Y along its final tangent.
use glam::Vec3;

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

    /// Alternating folded spikelets with a fine awn extending beyond each
    /// hull. The central axis has crossed faces so it survives edge-on views.
    pub fn rye() -> Self {
        let mut spike = Self::default();
        for side in [Vec3::X, Vec3::Z] {
            let a = spike.vertex(-side * 0.0018, 0.57);
            let b = spike.vertex(side * 0.0018, 0.81);
            let tip = spike.vertex(Vec3::Y * 0.117, 0.98);
            spike.indices.extend([a, b, tip]);
        }
        for i in 0..12 {
            let t = i as f32 / 11.;
            let theta = i as f32 * (std::f32::consts::PI + 0.33);
            let (s, c) = theta.sin_cos();
            let radial = Vec3::new(c, 0., s);
            let size = 0.66 + 0.34 * (1. - (t * 2. - 1.).powi(2));
            let edge = Vec3::new(-s, 0., c) * 0.0035 * size;
            let base = Vec3::Y * (0.001 + 0.097 * t);
            let tip = base + (Vec3::Y * 0.023 + radial * (0.012 - 0.008 * t)) * size;
            let mid = base.lerp(tip, 0.46);
            let stem = spike.vertex(base, 0.51);
            let a = spike.vertex(mid - edge, 0.75);
            let ridge = spike.vertex(mid + radial * 0.0036, 1.08);
            let b = spike.vertex(mid + edge, 0.69);
            let point = spike.vertex(tip, 1.);
            let awn = spike.vertex(tip + (tip - base) * 0.85, 1.36);
            spike.indices.extend([
                stem, a, ridge, stem, ridge, b, a, point, ridge, ridge, point, b, ridge, awn, point,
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
    fn a_single_reusable_spike_has_real_folds_and_no_flat_triangles() {
        let spike = Spike::rye();
        assert_eq!(spike.positions.len() / 3, spike.traits.len() / 2);
        assert!(spike.indices.len() / 3 <= 64);
        let point = |i: u32| Vec3::from_slice(&spike.positions[i as usize * 3..]);
        for &[a, b, c] in spike.indices.as_chunks::<3>().0 {
            let area = (point(b) - point(a)).cross(point(c) - point(a)).length();
            assert!(area > 1e-8);
        }
    }
}
