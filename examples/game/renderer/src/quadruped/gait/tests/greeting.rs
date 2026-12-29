//! Both ends of the greeting, using the shipped rigs and the actual
//! head motion. A palm can reach a fixed marker yet miss a moving cat.
use super::*;
use crate::greeting::{Stance, Visit};
use crate::motion_bank::Clip;
use crate::rig_fixture::{hand, player};
use game_sim::mobpit::companion::{GREETING, GREETING_STEP};
use glam::{DQuat as Q, DVec3 as V};

#[test]
fn the_hand_follows_the_head_and_the_feet_stay_on_the_slope() {
    let models = ["kael", "lyra"].map(player);
    for (kind, across, ahead, turn) in [
        (DOG, 0.796, -0.038, 0.27),
        (CAT, 0.575, 0., 0.24),
        (GOAT, 0.89, -0.083, 0.21),
    ] {
        let breed = Breed(kind);
        let scale = f64::from(breed.scale());
        for side in [-1., 1.] {
            let arm = usize::from(side < 0.);
            let yaw: f64 = side * turn;
            let rotation = Q::from_rotation_y(yaw);
            let axis = Vec2::from_angle(yaw as f32);
            let root = Root {
                xy: glam::DVec2::ZERO,
                heading: yaw as f32,
            };
            for (fps, grade, reduced, stature) in [
                (30, 0., false, [1.; 3]),
                (60, -0.102, false, [0.8845, 1.088, 0.9025]),
                (120, 0.101, true, [1.154, 0.934, 1.13]),
            ] {
                let dt = 1. / f64::from(fps);
                let floor = |x: f64, z: f64| grade * side * z - 0.072 * x;
                let base = V::new(ahead, floor(ahead, across * side), across * side);
                let mut animal = Motion::new(breed, 79);
                let mut visit = Visit::default();
                let mut previous = [None, None];
                for frame in 0..4 * fps {
                    let tick = 30 * frame / fps;
                    let stamp = GREETING - tick as u8 / GREETING_STEP;
                    let mut stride = ground_stride(dt as f32, 0., root);
                    stride.reduced = reduced;
                    stride.owner = V::new(-base.x, base.z, -base.y).as_vec3();
                    stride.state = stamp;
                    let pose = animal.sample(stride, |p| {
                        let d = axis.rotate(Vec2::new(p.x, -p.y));
                        Some(floor(d.x.into(), (-d.y).into()) as f32)
                    });
                    let points = pose
                        .touch(breed, -side as f32)
                        .map(|p| base + rotation * V::from_array(p.map(f64::from)) * scale);
                    visit.advance(kind, stamp, Some(points), dt, reduced);
                    for (index, (rig, rest, legs)) in models.iter().enumerate() {
                        let mut body =
                            Clip::Idle.sample(f64::from(frame) * dt / Clip::Idle.duration());
                        let mut hips = *rest + body.hips;
                        visit.pose(
                            Stance {
                                rig,
                                legs: legs.each_ref(),
                                rest: *rest,
                                stature,
                                heading: 0.,
                            },
                            |x, y| Some(floor(x, -y)),
                            &mut body,
                            &mut hips,
                        );
                        if let Some(last) = previous[index] {
                            for (i, (q, r)) in body.q.iter().zip(last).enumerate() {
                                assert!(
                                    q.dot(r).abs() > 0.963,
                                    "jump on bone {i} at {fps} fps, {kind} tick {tick}"
                                );
                            }
                        }
                        previous[index] = Some(body.q);
                        if !(42..=88).contains(&tick) {
                            continue;
                        }
                        let (wrist, angle) = hand(rig, arm, &body, hips);
                        let finger = V::new(side * rig.knuckle.x, rig.knuckle.y, rig.knuckle.z);
                        let world = |p| {
                            Q::from_rotation_y(std::f64::consts::FRAC_PI_2)
                                * (V::from_array(stature) * p)
                        };
                        let palm = world(wrist + angle * finger * 0.81);
                        let [a, b, _] = points;
                        let t = (palm - a).dot(b - a) / (b - a).length_squared();
                        let gap = palm.distance(a.lerp(b, t));
                        assert!((-0.1..1.1).contains(&t) && (0.018..0.033).contains(&gap),
                            "missed {kind} on grade {grade}, frame {frame} model {index} side {side}, {t} along stroke, {gap} m away");
                        for (j, leg) in legs.iter().enumerate() {
                            let start = 14 + 4 * j;
                            let thigh = body.q[0] * body.q[start];
                            let shin = thigh * body.q[start + 1];
                            let knee = hips + body.q[0] * leg.socket + thigh * leg.thigh;
                            let ankle = knee + shin * leg.shin;
                            let flat = (*rest + leg.socket + leg.thigh + leg.shin).y;
                            let sole = if kind == CAT && arm == j {
                                let k = world(knee);
                                assert!((0.05..0.15).contains(&(k.y - floor(k.x, k.z))));
                                V::new(leg.toe.x, -0.071, 0.216) * (rest.y / 0.9652)
                            } else {
                                V::NEG_Y * flat
                            };
                            let toe = world(ankle + shin * body.q[start + 2] * sole);
                            assert!(
                                (toe.y - floor(toe.x, toe.z)).abs() < 0.006,
                                "{kind} on {grade}, unsupported shoe {j}, {toe:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_muzzle_follows_contact_even_without_sound() {
    for (kind, start, end) in [(DOG, 1.67, 1.98), (CAT, 1.29, 1.48), (GOAT, 1.32, 1.66)] {
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut animal = Motion::new(Breed(kind), 92);
            let mut peak = 0.0_f32;
            let mut sniff = 1.0_f32;
            for frame in 0..(4 * fps) {
                let t = frame as f32 * dt;
                let mut step = ground_stride(dt, 0., Root::default());
                step.state = GREETING - (frame * 30 / fps) as u8 / GREETING_STEP;
                let jaw = animal.sample(step, |_| Some(0.)).rows[3][2];
                if (start..end).contains(&t) {
                    peak = peak.max(jaw);
                    sniff = sniff.min(jaw);
                } else if t < 1. || t > 2.55 {
                    if kind == DOG && t > 0.42 {
                        assert!(jaw > 0.07);
                    } else if kind != DOG {
                        assert_eq!(jaw, 0.);
                    }
                }
            }
            match kind {
                DOG => assert!(sniff < 0.012),
                CAT => assert!((0.012..0.02).contains(&peak)),
                _ => assert!((0.093..0.115).contains(&peak)),
            }
        }
    }
}
