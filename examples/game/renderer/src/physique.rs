//! Rest-space shape keys shared by skin, garments and equipment. No input
//! depends on the current joint pose. A waistband and the skin under it
//! therefore get the same adjustment even during an attack or in flight.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3 as V;
use game_sim::vesper::PHYSIQUE;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as V;

pub const COUNT: usize = PHYSIQUE.len();

pub fn amount(word: u32, index: usize) -> f64 {
    signed(PHYSIQUE[index].read(word))
}

fn signed(nibble: u32) -> f64 {
    if nibble < 8 {
        f64::from(nibble) / 7.
    } else {
        (f64::from(nibble) - 16.) / 8.
    }
}

fn smooth(start: f64, end: f64, x: f64) -> f64 {
    let u = ((x - start) / (end - start)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// A wider hip alters the arm swing envelope even though the joint
/// positions stay fixed. Bias the relaxed upper arms out by at most 9°.
pub fn arm_clearance(word: u32, pouch: bool, armor: bool) -> f64 {
    use game_sim::vesper::{BICEPS, HIP_WIDTH, THIGHS};
    let extra = |field: game_sim::vesper::Field| signed(field.read(word)).max(0.);
    (0.083 * extra(HIP_WIDTH)
        + 0.024 * extra(THIGHS)
        + 0.04 * extra(BICEPS)
        + 0.05 * f64::from(pouch)
        + 0.022 * f64::from(armor))
    .min(0.157)
}

pub fn deltas(p: V, frame: usize) -> [V; COUNT] {
    let V { x, y, z } = p;
    let a = x.abs();
    let sign = x.signum();
    let y = y * [1.7 / 1.82, 1.][frame];
    if !(0.36..1.52).contains(&y) || a > 0.61 {
        return [V::ZERO; COUNT];
    }
    // Let side pockets move with the pelvis. Fall off to the empty
    // space between hip and wrist over a wider band than the chest.
    let trunk = smooth(0.404, 0.196, a);
    let ribs = smooth(0.335, 0.194, a);
    let upper = if frame == 0 {
        // On the broader ribcage, change the spread of the pectorals and
        // upper back. Keep the profile shallow below the sternum.
        ribs * smooth(1.065, 1.252, y) * smooth(1.437, 1.30, y)
    } else {
        ribs * smooth(1.095, 1.196, y) * smooth(1.387, 1.255, y)
    };
    let lower = trunk * smooth(0.60, 0.81, y) * smooth(1.143, 0.946, y);
    let middle = trunk * smooth(0.833, 1.042, y) * smooth(1.26, 1.081, y);

    // Taper a shoulder adjustment down each upper arm and into the neck.
    // Elbows, wrists, grips and the head retain the original bind pose.
    let span = smooth(0.043, 0.189, a)
        * smooth(0.445, 0.217, a)
        * smooth(1.111, 1.30, y)
        * smooth(1.403, 1.338, y).max(smooth(0.092, 0.16, a) * smooth(1.51, 1.41, y));
    let shoulders = V::X * (0.042 * span * sign);
    let chest = V::new(
        x * [0.125, 0.074][frame],
        0.,
        [0.022, 0.047][frame] * smooth(0.018, 0.154, z)
            - [0.009, 0.003][frame] * smooth(-0.021, -0.103, z),
    ) * upper;
    let waist = V::new(x * 0.226, 0., (z - 0.031) * 0.132) * middle;
    let belly = V::Z * (0.049 * smooth(0.017, 0.144, z) * middle);
    let hips = V::X * (x * 0.216 * lower);
    // Change depth independently from width. A linear taper through the
    // posterior half keeps the surface ordered even at minimum projection.
    let seat = V::Z * ((z - 0.032).min(0.) * 0.435 * lower);
    let knee_to_hip = smooth(0.418, 0.642, y) * smooth(0.935, 0.712, y) * trunk;
    let axis = 0.145 - 0.118 * (y - 0.478);
    let thighs =
        V::new((x - sign * axis) * smooth(0., 0.058, a), 0., z - 0.019) * 0.256 * knee_to_hip;
    let dx = a - [0.198, 0.178][frame];
    let dy = y - 1.381;
    let along = (dx - dy) * std::f64::consts::FRAC_1_SQRT_2;
    let cross = (dx + dy) * 0.5;
    // Bound the adjustment across the arm as well as down its length.
    // A point on the pelvis can project onto the humerus axis too.
    let arm = smooth(0.174, 0.27, a)
        * smooth(-0.047, 0.098, along)
        * smooth(0.504, 0.255, along)
        * smooth(0.147, 0.051, cross.abs())
        * smooth(1.024, 1.133, y);
    let biceps = V::new(sign * cross, cross, z + 0.019) * 0.312 * arm;
    [shoulders, chest, waist, belly, hips, seat, thighs, biceps]
}

/// First-order inverse-transpose of the same local map. Project away the
/// component along the normal, which is removed by normalization anyway.
pub fn normal_deltas(p: V, n: V, frame: usize, base: &[V; COUNT]) -> [V; COUNT] {
    let h = 0.0005;
    let [x, y, z] = [V::X, V::Y, V::Z].map(|axis| deltas(p + axis * h, frame));
    std::array::from_fn(|i| {
        let d = V::new(
            (base[i] - x[i]).dot(n),
            (base[i] - y[i]).dot(n),
            (base[i] - z[i]).dot(n),
        ) / h;
        d - n * d.dot(n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_wider_build_needs_room_for_the_hands() {
        assert_eq!(arm_clearance(0, false, false), 0.);
        assert_eq!(arm_clearance(0x8888_8888, false, false), 0.);
        assert!(arm_clearance(0, true, false) > 0.);
        assert!(arm_clearance(0x7777_7777, true, true) <= 9f64.to_radians());
        assert!(arm_clearance(0x7777_7777, false, false) > 0.14);
    }

    #[test]
    fn extreme_settings_keep_torso_layers_in_order() {
        // Try every signed endpoint combination along the chest, pelvis,
        // forearm, waistband and side seams on each frame. Reversing the
        // local axes would turn a pocket or a patch of the skin inside out.
        let mut worst = (f64::MAX, V::ZERO, 0, 0);
        for frame in [0, 1] {
            let scale = [1.82 / 1.7, 1.][frame];
            for y in (500..1500).step_by(20) {
                for x in (0..=470).step_by(10) {
                    for z in [
                        -0.15, -0.09, -0.055, 0., 0.039, 0.076, 0.091, 0.115, 0.164, 0.21,
                    ] {
                        let p = V::new(f64::from(x) / 1000., f64::from(y) * scale / 1000., z);
                        let base = deltas(p, frame);
                        let columns = [V::X, V::Y, V::Z].map(|v| {
                            let q = deltas(p + v * 0.0005, frame);
                            std::array::from_fn::<_, COUNT, _>(|i| (q[i] - base[i]) * 2000.)
                        });
                        let mask = (0..COUNT).fold(0usize, |m, i| {
                            if columns.iter().any(|c| c[i].length_squared() > 1e-12) {
                                m | 1 << i
                            } else {
                                m
                            }
                        });
                        let mut signs = mask;
                        loop {
                            let [x, y, z] = std::array::from_fn(|j| {
                                let mut axis = [V::X, V::Y, V::Z][j];
                                for (i, d) in columns[j].iter().enumerate() {
                                    axis += *d * if signs & (1 << i) != 0 { 1. } else { -1. };
                                }
                                axis
                            });
                            let det = x.dot(y.cross(z));
                            if det < worst.0 {
                                worst = (det, p, frame, signs);
                            }
                            if signs == 0 {
                                break;
                            }
                            signs = (signs - 1) & mask;
                        }
                    }
                }
            }
        }
        assert!(worst.0 > 0.025, "{worst:?}");
    }
    #[test]
    fn signed_choices_and_separate_profiles() {
        for (i, field) in PHYSIQUE.iter().enumerate() {
            assert_eq!(amount(0, i), 0.);
            assert_eq!(amount(field.set(0, 8), i), -1.);
            assert_eq!(amount(field.set(0, 7), i), 1.);
            for j in 0..COUNT {
                if j != i {
                    assert_eq!(amount(field.set(0, 15), j), 0.);
                }
            }
        }
        for frame in 0..=1 {
            let scale = [1.82 / 1.7, 1.][frame];
            let rear = V::new(0.084, 0.854 * scale, -0.103);
            let delta = deltas(rear, frame);
            assert!(delta[5].z < -0.055);
            assert_eq!(delta[5].x, 0.);
            assert!(delta[4].x > 0.016);
            assert_eq!(delta[4].z, 0.);
            assert_eq!(delta[1], V::ZERO);
            assert_eq!(deltas(V::new(0.2, 0.94 * scale, 0.03), frame)[7], V::ZERO);
            let chest = V::new(0.08, 1.236 * scale, 0.153);
            let gain = deltas(chest, frame)[1];
            assert!(gain.z > 0.020);
            if frame == 0 {
                assert!(gain.z < 0.024 && gain.x > 0.009);
                let back = V::new(0., 1.25 * scale, -0.10);
                assert!(deltas(back, frame)[1].z < -0.008);
            } else {
                assert!(gain.z > 0.045 && gain.x < 0.007);
            }
            assert_eq!(deltas(chest, frame)[5], V::ZERO);
            assert_eq!(deltas(V::new(0.61, 1.1, 0.), frame), [V::ZERO; COUNT]);
            assert_eq!(deltas(V::new(0.03, 1.61, 0.), frame), [V::ZERO; COUNT]);
            for normal in normal_deltas(rear, V::NEG_Z, frame, &delta) {
                assert!(normal.is_finite());
            }
        }
    }
}
