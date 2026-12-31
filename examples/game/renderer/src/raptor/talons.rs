//! Feet in the standing pose, before the torso tips forward in flight.
//! At rest each toe fits the curved shoulder pad. The bend about the
//! knuckles happens before the ankle swings back under the tail.
use super::{ease, linear, scatter, Plumage, FOOT, PI, TAU};
use glam::{DQuat, DVec3, Vec3};

pub(crate) const SCALE: f64 = 0.83;
pub(crate) const PITCH: f64 = 0.70;
pub(crate) const GRIP: [f32; 3] = [0.022, -0.211, -0.026];

/// Offset between the pitched torso and the pad in player coordinates.
pub(crate) fn perched_root(point: DVec3, yaw: f64) -> DVec3 {
    point - DQuat::from_rotation_y(yaw) * DVec3::from_array(GRIP.map(f64::from)) * SCALE
}

const TOE: u8 = 10;
const CLAW: u8 = 11;
const LEATHER: u8 = 12;
const BRASS: u8 = 13;

// Slightly lower over the outside of the upper arm. Leave room to curl
// the rear toe against the three forward ones.
fn height(x: f32, z: f32) -> f32 {
    -0.21 * z - 2.64 * z * z - 6.7 * x * x
}

// Midpoint of the longest front claws with the toes open, in the
// unpitched body frame. The GPU swings the feet about the same joint.
pub(super) fn contact(swing: f64) -> DVec3 {
    let reach = FRONT + HOOK;
    let depth = (height(reach, STANCE) + height(reach, -STANCE)) * 0.5;
    let claw = DVec3::new(
        f64::from(GRIP[0] + reach),
        f64::from(GRIP[1] + depth + TIP),
        0.,
    );
    let hinge = DVec3::new(0.008, -0.073, 0.);
    DQuat::from_rotation_z(-PITCH) * (hinge + DQuat::from_rotation_z(swing) * (claw - hinge))
}
const FRONT: f32 = 0.054;
const HOOK: f32 = 0.022;
const STANCE: f32 = 0.041;
const TIP: f32 = -0.0002;

mod guard;
pub(crate) use guard::{guard, Perch};

fn shank(m: &mut Plumage, owl: bool, side: f32, ankle: Vec3) {
    let knee = Vec3::new(-0.023, -0.121, 0.051 * side);
    let start = Vec3::new(0.012, -0.044, 0.042 * side);
    let end = ankle.lerp(knee, if owl { 0.11 } else { 0.48 });
    let boot = |t: f32, az: f32, fluff: f32| {
        let bias = 1. - t;
        let axis = start * bias * bias + knee * (2. * t * bias) + end * t * t;
        let (s, c) = az.sin_cos();
        let w = 0.017 + 0.037 * (PI * (0.128 + 0.872 * t)).sin() + fluff;
        axis + Vec3::new(w * 1.12 * c, 0.012 * c * t, w * 0.76 * s)
    };
    let pale = Vec3::from(linear(if owl { 0xf7f6f1 } else { 0xecd3a9 }));
    let shade = Vec3::from(linear(if owl { 0xcdd1dc } else { 0x5f3b2e }));
    let pigment = |t: f32, az: f32| {
        let bars = ease(
            0.35,
            0.92,
            (az * 9. + 0.48 * (az * 11.).sin() + t * 2.7).cos(),
        );
        pale.lerp(shade, 0.13 + bars * (0.85 - t * 0.42)) * (0.39 + 0.61 * t)
    };
    m.grid(FOOT, [12, 14], [6, 8], |t, u| {
        (boot(t, TAU * u, 0.).into(), pigment(t, TAU * u).into())
    });
    let mut random = scatter(117);
    let wisps = if m.distant { 0 } else { 138 };
    for i in 0..wisps {
        let root = 0.26 + 0.69 * (i as f32 / 138.);
        let az = TAU * (i as f32 * 0.618034 + 0.037 * random()).fract();
        let length = 0.16 + 0.129 * random();
        let tone = 0.87 + 0.22 * random();
        m.patch(FOOT, 2, 1, |t, u| {
            let angle = az + 0.18 * (2. * u - 1.) * (1. - 0.937 * t * t);
            let down = root + length * t;
            let mut p = boot(down.min(1.), angle, 0.006 * t);
            p.y -= 0.054 * (down - 1.).max(0.);
            (
                p.into(),
                (pigment(down, az) * tone * (0.87 + 0.24 * t)).into(),
            )
        });
    }
    let base = Vec3::from(linear(if owl { 0x91887a } else { 0xd09743 }));
    m.grid(FOOT, [14, 10], [6, 6], |t, u| {
        let (s, c) = (TAU * u).sin_cos();
        let r = 0.011 + 0.0048 * (2. * t - 1.).powi(2);
        let p = knee.lerp(ankle, t) + Vec3::new(c * r, (t - 0.5) * (-0.005), s * r);
        let ring = if ((t * 14.).round() as u32).is_multiple_of(2) {
            0.74
        } else {
            1.
        };
        (p.into(), (base * ring * (0.43 + 0.57 * t)).into())
    });
}

// The cross-section stays square to the curve through the hook.
fn tube(
    m: &mut Plumage,
    joint: u8,
    segments: u32,
    [a, b, c]: [Vec3; 3],
    shape: impl Fn(f32) -> (f32, Vec3),
) {
    m.grid(joint, [segments, 8], [4, 4], |t, u| {
        let (s, cos) = (TAU * u).sin_cos();
        let axis = a.lerp(b, t).lerp(b.lerp(c, t), t);
        let tangent = (b - a).lerp(c - b, t).normalize_or_zero();
        let cross = tangent.cross(Vec3::Z).normalize_or_zero();
        let up = tangent.cross(cross);
        let (radius, ink) = shape(t);
        let normal = cross * cos + up * s;
        (
            (axis + radius * normal).into(),
            (ink * (0.8 + 0.17 * normal.y)).into(),
        )
    });
}

pub(super) fn build(m: &mut Plumage, owl: bool, side: f32) {
    let grip = Vec3::from(GRIP);
    let sole = |x: f32, z: f32, y: f32| grip + Vec3::new(x, height(x, z) + y, z);
    let z = side * STANCE;
    let ankle = sole(-0.012, z, 0.012);
    shank(m, owl, side, ankle);
    let foot = Vec3::from(linear(if owl { 0x81786e } else { 0xc5903c }));
    let horn = Vec3::from(linear(if owl { 0x211e22 } else { 0x221c20 }));
    for digit in -1..=2 {
        let rear = digit == 2;
        let x = match digit {
            0 => FRONT,
            2 => -0.052,
            _ => 0.042,
        };
        let spread = if rear {
            -0.009 * side
        } else {
            digit as f32 * 0.023
        };
        let end = z + spread;
        let knuckle = sole(x, end, 0.009);
        let hinge = sole(0.5 * x - 0.005, end, 0.013);
        tube(m, TOE, 10, [ankle, hinge, knuckle], |t| {
            let band = (5. * PI * t).sin().powi(2);
            let width = 0.0108 - 0.003 * t + 0.00054 * band;
            (width, foot * (0.8 + 0.18 * band))
        });
        let direction = x.signum();
        let point = x + HOOK * direction;
        let tip = sole(point, end, TIP);
        let arch = knuckle + Vec3::new(0.030 * direction, 0.002, 0.);
        tube(m, CLAW, 9, [knuckle, arch, tip], |t| {
            let width = 0.00682 * (1. - t.powf(1.28)).max(0.026);
            (width, horn * (1. - 0.73 * t))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Vec2, Vec3Swizzles};

    // Sample actual triangles. Interpolating the leather can change
    // the clearance even if the analytical surface still fits the toes.
    fn pad(guard: &Plumage, xz: Vec2) -> Option<f32> {
        let points = guard.positions.as_chunks::<3>().0;
        for tri in guard.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from(points[i as usize]));
            let u = (b - a).xz();
            let v = (c - a).xz();
            let r = xz - a.xz();
            let area = u.perp_dot(v);
            if area.abs() < 1e-10 {
                continue;
            }
            let s = r.perp_dot(v) / area;
            let t = u.perp_dot(r) / area;
            if s >= -1e-5 && t >= -1e-5 && s + t <= 1.00001 {
                return Some(a.y + (b.y - a.y) * s + (c.y - a.y) * t);
            }
        }
        None
    }

    #[test]
    fn pad_reaches_the_arm_across_builds_and_hairstyles() {
        use crate::wardrobe::Outfit;
        use game_sim::vesper::{Kit, BUILD, COAT, EVERYDAY, SHOULDERS};
        let yaw = -1.22;
        let yaw_to_local = DQuat::from_rotation_y(-yaw);
        for name in ["kael", "lyra"] {
            let (rig, _, _) = crate::rig_fixture::player(name);
            let arm = -rig.chain[0].iter().map(|p| p.x).sum::<f64>();
            for build in 0..=7 {
                for (slot, layer) in [(COAT, 0), (COAT, 1), (COAT, 2), (SHOULDERS, 2)] {
                    let outfit = Outfit {
                        look: BUILD.set(0, build),
                        kit: Kit(slot.set(EVERYDAY, layer)),
                        physique: 0,
                        stowed: false,
                        close: true,
                        fine: false,
                    };
                    let width = outfit.scale()[0];
                    let shoulder = DVec3::new(0.23, 1.46, -0.17);
                    for hair in [0., 0.083, 0.148, 0.178] {
                        let grip = Perch::fit(shoulder, yaw, outfit, arm, hair);
                        let local = yaw_to_local * (grip.point - shoulder);
                        let clearance = local.z + (arm - hair.max(0.080)) * width;
                        // Includes the inward swing of the shoulder as
                        // the keeper lifts their chin toward the bird.
                        assert!(clearance > 0.1, "{name}, {build}, {hair}: {clearance}");
                        assert!((local.z - grip.extension).abs() < 0.034);
                        assert!((0.6..=1.).contains(&grip.lining));
                        assert!(grip.extension >= 0. && grip.extension < 0.16);
                        assert!(local.x.abs() < 1e-9 && grip.yaw == yaw);
                    }
                }
            }
        }
    }

    #[test]
    fn eight_claw_tips_grip_the_shoulder_pad() {
        for detail in [false, true] {
            let saddle = guard(detail);
            assert!(saddle.indices.len() / 3 < if detail { 4500 } else { 900 });
            let shoulder = DVec3::new(0.142, 1.47, -0.079);
            let yaw = 0.91;
            let root = perched_root(shoulder, yaw);
            let rotation = DQuat::from_rotation_y(yaw);
            let torso = rotation * DQuat::from_rotation_z(PITCH);
            let bind = glam::Quat::from_rotation_z(-PITCH as f32);
            for owl in [false, true] {
                for side in [-1., 1.] {
                    let mut leg = Plumage {
                        distant: !detail,
                        ..Default::default()
                    };
                    build(&mut leg, owl, side);
                    let mut forward = 0;
                    let mut rear = 0;
                    let mut peak = 0_f32;
                    for (p, &[joint, t]) in leg
                        .positions
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(leg.uv.as_chunks::<2>().0)
                    {
                        if (joint.round() as u8) != CLAW || t != 1. {
                            continue;
                        }
                        let toe = (bind * Vec3::from(*p)).as_dvec3();
                        let world = root + torso * toe * SCALE;
                        let contact = (rotation.inverse() * (world - shoulder) / SCALE).as_vec3();
                        let y = pad(&saddle, contact.xz()).expect("claw missed the pad");
                        let gap = (y - contact.y).abs() * SCALE as f32;
                        peak = peak.max(gap);
                        if joint == f32::from(CLAW) {
                            if contact.x > 0. {
                                forward += 1;
                            } else {
                                rear += 1;
                            }
                        }
                    }
                    assert_eq!((forward, rear), (3, 1));
                    assert!(peak < 0.001, "detail {detail}, clearance {peak} m");
                }
            }
        }
    }
}
