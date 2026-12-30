//! A caster outside the camera may still shadow something in the frame.
//! Sweep its box along the sun rays and keep any possible intersection.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;

use std::ops::Range;

pub(super) fn submission(visible: Range<usize>, lit: Range<usize>) -> Range<usize> {
    if visible.is_empty() {
        lit
    } else if lit.is_empty() {
        visible
    } else {
        visible.start.min(lit.start)..visible.end.max(lit.end)
    }
}

pub struct Sun {
    target: Vector3,
    across: [Vector3; 2],
    extent: f64,
    // Camera planes and the rate at which a light ray approaches each.
    planes: [(Vector3, f64, f64); 6],
}

impl Sun {
    pub fn new(
        planes: [(Vector3, f64); 6],
        position: Vector3,
        target: Vector3,
        up: Vector3,
        extent: f64,
    ) -> Self {
        let ray = (target - position).normalize_or_zero();
        let right = ray.cross(up).normalize_or_zero();
        Self {
            target,
            across: [right, right.cross(ray)],
            extent,
            planes: planes.map(|(n, c)| (n, c, n.dot(ray))),
        }
    }

    pub fn reaches_view(&self, min: Vector3, max: Vector3) -> bool {
        let center = (min + max) * 0.5;
        // The 98 m map covers 2048 texels. Allow for filtered taps, normal
        // and depth bias, and rounding at the camera and shadow boundaries.
        let half = (max - min) * 0.5 + Vector3::splat(0.5);
        for axis in self.across {
            if axis.dot(center - self.target).abs() > self.extent + axis.abs().dot(half) {
                return false;
            }
        }
        let mut enter = 0_f64;
        let mut exit = f64::INFINITY;
        for &(normal, offset, rate) in &self.planes {
            let start = normal.dot(center) + offset + normal.abs().dot(half);
            // At distance t, at least one corner must still lie inside
            // each plane. All six intervals must overlap at some t >= 0.
            if rate < 0. {
                exit = exit.min(-start / rate);
            } else if start < 0. {
                if rate == 0. {
                    return false;
                }
                enter = enter.max(-start / rate);
            }
            if enter > exit {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_covers_camera_and_offscreen_casters_even_when_they_are_disjoint() {
        for (visible, lit, sent) in [
            (0..0, 0..0, 0..0),
            (15..90, 0..0, 15..90),
            (0..0, 15..90, 15..90),
            (15..90, 30..60, 15..90),
            (45..90, 15..60, 15..90),
            (15..30, 60..90, 15..90),
        ] {
            assert_eq!(submission(visible, lit), sent);
        }
    }

    #[test]
    fn offscreen_casters_can_reach_the_camera_only_along_the_light_ray() {
        let [x, y, z] = [Vector3::X, Vector3::Y, Vector3::Z];
        let planes = [x, -x, y, -y, z, -z].map(|n| (n, 1.));
        let sun = Sun::new(planes, y - x, Vector3::ZERO, y, 10.);
        for (center, casts) in [
            (Vector3::ZERO, true),
            ((y - x) * 12., true),  // upstream of a visible receiver
            ((x - y) * 12., false), // downstream
            (y * 8. - x, false),    // leaves X before entering Y
            (z * 1.4, true),        // filter taps at the camera edge
            (z * 3., false),        // light parallel to the missed plane
        ] {
            assert_eq!(
                sun.reaches_view(center - 0.1, center + 0.1),
                casts,
                "{center}"
            );
        }
        let sun = Sun::new(planes, y, Vector3::ZERO, y, 10.);
        assert!(sun.reaches_view(-x, x));
        let narrow = Sun::new(planes, z, Vector3::ZERO, y, 0.2);
        assert!(!narrow.reaches_view(x, x));
    }
}
