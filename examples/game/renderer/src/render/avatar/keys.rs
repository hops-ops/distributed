//! Sampling for Vesper's linear glTF tracks. A single cursor serves every
//! joint keyed at the same times. Tracks have already passed glTF validation.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Quaternion;
#[cfg(not(target_arch = "wasm32"))]
use glam::DQuat as Quaternion;

#[derive(Clone, Copy, Default)]
pub(super) struct Cursor {
    left: usize,
    right: usize,
    fraction: f64,
}

impl Cursor {
    pub fn seek(times: &[f64], time: f64) -> Self {
        // As in three-rs, the last of any coincident keys wins.
        let upper = times.partition_point(|&t| t <= time);
        let left = upper.saturating_sub(1);
        let right = upper.min(times.len() - 1);
        Self {
            left,
            right,
            fraction: if left == right {
                0.
            } else {
                (time - times[left]) / (times[right] - times[left])
            },
        }
    }

    pub fn rotation(self, keys: &[Quaternion]) -> Quaternion {
        let a = keys[self.left];
        if self.left == self.right {
            return a;
        }
        a.slerp(keys[self.right], self.fraction).normalize()
    }

    pub fn components(self, keys: &[f64], out: &mut [f64]) {
        let a = self.left * out.len();
        let b = self.right * out.len();
        for (i, value) in out.iter_mut().enumerate() {
            *value = keys[a + i] + (keys[b + i] - keys[a + i]) * self.fraction;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coincident_keys_and_endpoints_match_all_bound_channels() {
        let times = [1., 2., 2., 4.];
        let weights = [0., 1., 0.25, 0.75, 0.5, 0.5, 1., 0.];
        let rotations = [0., 0.25, 0.5, 1.].map(Quaternion::from_rotation_y);
        for (time, expected) in [(0., 0.), (1.5, 0.125), (2., 0.5), (3., 0.75), (4.5, 1.)] {
            let cursor = Cursor::seek(&times, time);
            let mut out = [0.; 2];
            cursor.components(&weights, &mut out);
            assert_eq!(out, [expected, 1. - expected]);
            let q = cursor.rotation(&rotations);
            assert!(q.dot(Quaternion::from_rotation_y(expected)).abs() > 1. - 1e-12);
        }
        assert_eq!(Cursor::seek(&[0.], 3.).rotation(&rotations), rotations[0]);
    }
}
