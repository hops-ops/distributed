use super::limbs::{len, pad};
use super::*;
use game_sim::mobpit::companion::{FLIGHT, GUARD};
use std::f32::consts::PI;

mod greeting;

fn ground_stride(dt: f32, speed: f32, root: Root) -> Stride {
    Stride {
        dt,
        speed,
        root,
        level: 1,
        state: 0,
        guarding: false,
        swimming: false,
        descent: 0.,
        exposure: wet::Exposure::default(),
        reduced: false,
        owner: glam::Vec3::ZERO,
    }
}

#[test]
fn a_greeting_tracks_the_owner_on_either_side_without_stepping() {
    for (kind, leash) in [(DOG, 1.21), (CAT, 0.95), (GOAT, 1.28)] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            for heading in [0., PI * 0.5, PI, -PI * 0.46] {
                for side in [-1., 1.] {
                    let mut animal = Motion::new(breed, 0);
                    let mut alone = Motion::new(breed, 0);
                    let root = Root {
                        xy: glam::DVec2::new(39.97, 40.03),
                        heading,
                    };
                    let owner = Vec2::from_angle(heading).rotate(Vec2::new(0.36, -side * leash));
                    let mut last = 0.;
                    let mut tracking = false;
                    let mut blink = false;
                    let mut lifted = 0.;
                    for frame in 1..=fps * 2 {
                        let time = frame as f32 * dt;
                        let at_heel = Stride {
                            owner: owner.extend(0.),
                            ..ground_stride(dt, 0., root)
                        };
                        let p = animal.sample(at_heel, |_| Some(0.));
                        let neutral = alone.sample(ground_stride(dt, 0., root), |_| Some(0.));
                        assert_eq!(p.contacts, neutral.contacts);
                        assert_eq!(p.landed, neutral.landed);
                        let [_, pitch, yaw, lid] = p.rows[2];
                        assert!((yaw - last).abs() <= 5.31 * dt);
                        last = yaw;
                        if (0.4..0.56).contains(&time) && yaw.abs() < 0.5 {
                            tracking |= p.rows[12][3] * side > 0.14;
                        }
                        if (0.8..1.31).contains(&time) {
                            assert!(side * yaw > 0.74 && p.face(breed)[2] * side > 0.02);
                            blink |= lid > 0.9;
                        }
                        if frame == fps {
                            let face = glam::Vec3::from(p.face(breed));
                            let front = glam::Vec3::from(p.landmark(breed, Vec2::X))
                                - glam::Vec3::from(p.landmark(breed, Vec2::ZERO));
                            let target =
                                glam::vec3(0.36, 1.56, side * leash) - face * breed.scale();
                            let aligned = front.dot(target.normalize());
                            // Goat eyes look out to the sides of the skull.
                            assert!(
                                aligned > if kind == GOAT { 0.78 } else { 0.94 },
                                "{kind} {aligned}"
                            );
                        }
                        if kind == GOAT {
                            if time <= 0.67 {
                                lifted = pitch;
                            }
                            if (1. ..1.04).contains(&time) {
                                assert!(pitch < lifted - 0.035);
                            }
                        }
                    }
                    assert!(tracking);
                    assert_eq!(blink, kind == CAT);
                    assert!(last.abs() < 0.46);
                }
            }
        }
    }
}

#[test]
fn a_greeting_does_not_compete_with_combat_or_turn_through_the_back() {
    use game_sim::mobpit::companion::STRIKE;
    for kind in [DOG, CAT, GOAT] {
        for (owner, near) in [
            (glam::vec3(-1.2, 0.08, 0.), false),
            (glam::vec3(0.2, 4., 0.), false),
            (glam::vec3(0.3, -1., 2.), false),
            (glam::vec3(0.4, 1., 0.), true),
        ] {
            let mut at_heel = Motion::new(Breed(kind), 0);
            let mut alone = Motion::new(Breed(kind), 0);
            for frame in 0..86 {
                let mut step = ground_stride(1. / 60., 0., Root::default());
                if frame >= 60 {
                    step.state = (STRIKE << 5) | (FLIGHT - (frame - 60) / 2);
                }
                let other = Stride { owner, ..step };
                let p = at_heel.sample(other, |_| Some(0.));
                let control = alone.sample(step, |_| Some(0.));
                if !near {
                    assert_eq!(p.rows, control.rows);
                }
                if frame == 59 && near {
                    assert!(p.rows[2][2] < -0.75);
                }
                if frame >= 74 {
                    assert!(p.rows[2][2].abs() < 0.025);
                }
            }
        }
    }
}

#[test]
fn check_in_waits_for_the_shake_and_respects_reduced_motion() {
    for kind in [DOG, CAT, GOAT] {
        for reduced in [false, true] {
            let mut motion = Motion::new(Breed(kind), 0);
            let mut settled = None;
            for frame in 0..750 {
                let step = Stride {
                    owner: glam::vec3(0.36, -1.1, 0.),
                    swimming: frame < 60,
                    reduced,
                    ..ground_stride(1. / 60., 0., Root::default())
                };
                let pose = motion.sample(step, |_| Some(0.));
                let [bend, _, turn, _] = pose.rows[2];
                if reduced {
                    assert_eq!(turn, 0.);
                    assert_eq!(pose.rows[12][3], 0.);
                    if frame >= 150 {
                        let [swing, pitch, _, _] = pose.rows[3];
                        let tail = [swing, pitch];
                        assert_eq!(tail, *settled.get_or_insert(tail));
                    }
                } else if frame < 150 {
                    assert!(turn < 0.55);
                } else if frame == 210 {
                    assert!(turn > 0.76);
                } else if kind == GOAT && frame == 540 {
                    assert!(bend < -1. && turn.abs() < 0.19);
                }
            }
        }
    }
}

#[test]
fn skin_preserves_the_bank_and_unloads_each_foot_independently() {
    let mut dog = Motion::new(Breed(DOG), 19);
    let mut pose = dog.sample(ground_stride(0., 0., Root::default()), |_| Some(0.));
    for i in 0..=100 {
        for (j, grade) in [-0.87, -0.235, 0.042, 0.87].into_iter().enumerate() {
            pose.rows[12 + j][2] = grade;
            pose.contacts[j][3] = ((i + 25 * j) % 101) as f32 * 0.01;
        }
        for support in [1., 0.5, 0.] {
            pose.rows[1][2] = 1024. * (1. - support) + 0.19;
            let rows = pose.skin_rows();
            for (j, row) in rows[12..].iter().enumerate() {
                let code = (0.5 * row[2]).round();
                let grade = row[2] - 2. * code;
                assert!((grade - pose.rows[12 + j][2]).abs() <= 0.000004);
                let force = support * ease(0.32, 1., pose.contacts[j][3]);
                assert!((code / 63. - force).abs() < 0.008);
            }
        }
    }
}

#[test]
fn each_foot_leaves_one_print_per_landing() {
    for kind in [CAT, DOG, GOAT] {
        for hz in [30, 60, 120] {
            let mut animal = Motion::new(Breed(kind), 43);
            let mut at = Root::default();
            let dt = 1. / hz as f32;
            let mut steps = [0; 4];
            let mut airborne = [false; 4];
            for i in 0..hz * 3 {
                at.xy.x += f64::from(1.83 * dt);
                let pose = animal.sample(ground_stride(dt, 1.83, at), |_| Some(0.));
                for (j, [_, _, _, load]) in pose.contacts.into_iter().enumerate() {
                    if pose.landed[j] {
                        assert!(i > 0 && airborne[j] && load > 0.99);
                        airborne[j] = false;
                        assert!((0.1..=1.).contains(&animal.step_force(j)));
                        assert!(animal.step_force(0) > animal.step_force(2));
                        steps[j] += 1;
                    }
                    if airborne[j] {
                        assert!(load < 0.999, "missed landing on foot {j}");
                    }
                    airborne[j] |= i > 0 && load < 0.89;
                }
            }
            assert!(
                steps.iter().all(|&n| (3..=15).contains(&n)),
                "{kind} at {hz} Hz: {steps:?}"
            );
            // A recall across the map and swimming are not landings.
            at.xy.y += 40.;
            let wade = ground_stride(dt, 0., at);
            assert!(!animal.sample(wade, |_| Some(0.)).landed.contains(&true));
            for _ in 0..hz {
                let swim = Stride {
                    swimming: true,
                    ..ground_stride(dt, 1.83, at)
                };
                let pose = animal.sample(swim, |_| None);
                assert!(!pose.landed.contains(&true));
                assert_eq!(pose.ground.floor[3], 0.);
                assert_eq!(pose.ground.brush, [[0.; 4]; 5]);
            }
        }
    }
}

#[test]
fn panting_pauses_at_rest_and_stops_in_water() {
    let mut dog = Motion::new(Breed(DOG), 71);
    let mut closed = false;
    let mut resumed = false;
    let mut last = 0.;
    let stride = || ground_stride(1. / 60., 0., Root::default());
    for i in 0..(60 * 14) {
        let pose = dog.sample(stride(), |_| Some(0.));
        let angle = pose.rows[3][2];
        if i > 0 {
            assert!((angle - last).abs() < 0.022);
        }
        if pose.rows[1][3] > 0.94 {
            closed |= angle < 0.005;
            resumed |= closed && angle > 0.095;
        }
        last = angle;
    }
    assert!(closed && resumed);
    for _ in 0..60 {
        last = dog
            .sample(
                Stride {
                    swimming: true,
                    ..stride()
                },
                |_| Some(0.),
            )
            .rows[3][2];
    }
    assert!(last < 0.005);
}

#[test]
fn paddling_alternates_even_at_speed_and_recovers_above_the_power_stroke() {
    for kind in [CAT, DOG, GOAT] {
        for fps in [30, 60, 120] {
            for speed in [0., 2., 7.] {
                let mut animal = Motion::new(Breed(kind), 29);
                let dt = 1. / fps as f32;
                let mut last = [0.; 4];
                let mut stroke = [0.; 4];
                for i in 0..(3 * fps) {
                    let root = Root {
                        xy: glam::DVec2::new(f64::from(i) * f64::from(speed) / f64::from(fps), 0.),
                        heading: 0.,
                    };
                    let pose = animal.sample(
                        Stride {
                            swimming: true,
                            ..ground_stride(dt, speed, root)
                        },
                        |_| None,
                    );
                    check_legs(&pose, animal.breed);
                    let mut drives = [0.; 4];
                    for paw in 0..4 {
                        // Measure reach before the wrist flexes at reversal.
                        let x = pose.contacts[paw][0];
                        let y = pose.rows[5 + 2 * paw][3];
                        drives[paw] = x - last[paw];
                        last[paw] = x;
                        if i > 0 {
                            // Positive horizontal travel must be higher on
                            // average than the backward part of the loop.
                            stroke[paw] += (y - 0.18) * drives[paw];
                        }
                    }
                    if i > 0 {
                        for pair in drives.as_chunks::<2>().0 {
                            assert!(pair[0] * pair[1] < 1e-7, "{kind} {fps} {speed} {drives:?}");
                        }
                    }
                }
                assert!(
                    stroke.into_iter().all(|area| area > 0.08),
                    "{kind} {fps} {speed} {stroke:?}"
                );
            }
        }
    }
}

#[test]
fn first_sight_in_water_and_a_smooth_return_to_shore() {
    for kind in [CAT, DOG, GOAT] {
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut animal = Motion::new(Breed(kind), 11);
            let start = Stride {
                swimming: true,
                ..ground_stride(0., 2., Root::default())
            };
            let pose = animal.sample(start, |_| None);
            assert_eq!(pose.rows[1][2], 1024.);
            assert_eq!(pose.rows[3][3], 0.5);
            let mut blend = 1.;
            for _ in 0..fps {
                let on_land = Stride {
                    guarding: kind == DOG,
                    ..ground_stride(dt, 2., Root::default())
                };
                let pose = animal.sample(on_land, |_| Some(0.));
                let packed = pose.rows[1][2];
                let now = packed.floor() / 1024.;
                assert!(now <= blend && blend - now < 10. * dt);
                assert!((0.0..=0.29).contains(&packed.fract()));
                assert_eq!(pose.rows[3][3].floor(), f32::from(kind == DOG));
                assert!((0.45..0.50).contains(&pose.rows[3][3].fract()));
                blend = now;
            }
            assert_eq!(blend, 0.);
        }
    }
}

#[test]
fn shake_off_sends_the_same_drops_to_either_side_at_every_frame_rate() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        let mut reference = None;
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut motion = Motion::new(breed, 41);
            let step = || ground_stride(dt, 0., Root::default());
            let water = Stride {
                swimming: true,
                ..step()
            };
            motion.sample(water, |_| None);
            let mut drops = Vec::new();
            let mut sides = [0; 2];
            for i in 1..=2 * fps {
                let pose = motion.sample(step(), |_| Some(0.));
                let spray = pose.spray;
                let turned = spray.drops(breed, 41, PI * 0.5);
                for (a, b) in spray.drops(breed, 41, 0.).zip(turned) {
                    let time = i as f32 * dt + a.born;
                    assert!((0.62..1.49).contains(&time));
                    assert!((-dt - 1e-5..=1e-5).contains(&a.born));
                    assert!(a.position[1] * a.velocity[2] > 0.);
                    assert!((a.position[0] - b.position[1]).abs() < 1e-6);
                    assert!((a.velocity[2] + b.velocity[0]).abs() < 1e-6);
                    assert!(a.height > 0. && a.radius > 0.);
                    if kind == DOG {
                        assert!(pose.rows[3][2] < 0.01);
                    }
                    drops.push((time, a.position, a.velocity, a.radius));
                    sides[usize::from(a.position[1] > 0.)] += 1;
                }
                let frozen = motion.sample(ground_stride(0., 0., Root::default()), |_| Some(0.));
                assert_eq!(frozen.spray.drops(breed, 41, 0.).count(), 0);
            }
            assert!(sides.into_iter().all(|n| n >= 20));
            let expected = reference.get_or_insert_with(|| drops.clone());
            assert_eq!(drops.len(), expected.len());
            for (a, b) in drops.iter().zip(expected) {
                assert!((a.0 - b.0).abs() < 1e-5);
                assert_eq!((a.1, a.2, a.3), (b.1, b.2, b.3));
            }
        }
    }
}

#[test]
fn a_swimming_dog_takes_a_gradual_first_breath_on_land() {
    for hz in [30, 60, 120] {
        let mut dog = Motion::new(Breed(DOG), 11);
        let dt = 1. / hz as f32;
        let stride = |swimming| Stride {
            swimming,
            ..ground_stride(dt, 3.8, Root::default())
        };
        let mut previous = dog.sample(stride(true), |_| None).rows[3][2];
        assert_eq!(previous, 0.);
        for _ in 0..hz / 2 {
            let open = dog.sample(stride(false), |_| Some(0.)).rows[3][2];
            assert!(open - previous <= 0.37 * dt);
            previous = open;
        }
        assert!(previous > 0.08);
    }
}

/// Reconstruct the centre of the pad as the vertex shader does.
/// Every link has to retain its rest length through the full gait.
fn check_legs(pose: &Pose, breed: Breed) {
    for (i, &[contact, _, _, load]) in pose.contacts.iter().enumerate() {
        let [hip, elbow, hock, toe] = breed.leg(i >= 2);
        let [ax, ay, bx, by] = pose.rows[4 + i * 2];
        let [x, y, px, py] = pose.rows[5 + i * 2];
        let [_, forward, side, _] = pose.rows[12 + i];
        let c = (1. + forward * forward + side * side).sqrt().recip();
        let centre = [px - toe[1] * forward * c, py - toe[1] * (1. - c)];
        assert!(ay > y, "wrist above shoulder on limb {i}");
        assert!((len([ax, ay], [bx, by]) - len(hip, elbow)).abs() < 2e-6);
        assert!((len([bx, by], [x, y]) - len(elbow, hock)).abs() < 2e-6);
        assert!((len([x, y], centre) - len(hock, toe)).abs() < 2e-6);
        if load >= 0.98 {
            assert!((px + 0.014 - contact).abs() < 2e-6);
        }
    }
}

#[test]
fn sitting_and_standing_step_each_hind_paw_in_turn() {
    for kind in [DOG, CAT] {
        let mut fold = [0.; 15 * 30];
        for fps in [30, 60, 120] {
            let breed = Breed(kind);
            let mut motion = Motion::new(breed, 9);
            let mut last = [None; 4];
            let mut worst = 0f32;
            let mut swings = [0; 4];
            let mut airborne = [false; 4];
            let mut off = 0;
            let mut tucked = false;
            for frame in 1..=15 * fps {
                let pose = motion.sample(
                    Stride {
                        dt: 1. / fps as f32,
                        speed: 0.,
                        level: 1,
                        state: 0,
                        guarding: false,
                        swimming: false,
                        descent: 0.,
                        exposure: wet::Exposure::default(),
                        reduced: false,
                        owner: glam::Vec3::ZERO,
                        root: Root::default(),
                    },
                    |at| Some(at.x * 0.066 + at.y * 0.035),
                );
                check_legs(&pose, breed);
                // Sample the seated curl at the same wall times. A late
                // start here is magnified at the end of a long tail.
                if (frame * 30) % fps == 0 {
                    let reference = &mut fold[(frame * 30 / fps) - 1];
                    if fps == 30 {
                        *reference = pose.rows[1][3];
                    } else {
                        assert!((*reference - pose.rows[1][3]).abs() < 0.002);
                    }
                }
                let mut lifted = 0;
                for (i, [x, h, z, load]) in pose.contacts.into_iter().enumerate() {
                    if pose.landed[i] {
                        assert_eq!(motion.step_force(i), 0., "sitting and standing are quiet");
                    }
                    let position = glam::vec3(x, h, z);
                    if load >= 0.98 {
                        if let Some(previous) = last[i] {
                            worst = worst.max(position.distance(previous) * breed.scale());
                        }
                        last[i] = Some(position);
                    } else {
                        last[i] = None;
                    }
                    let up = load < 0.65;
                    swings[i] += u32::from(up && !airborne[i]);
                    airborne[i] = up;
                    lifted += u32::from(up);
                }
                off = off.max(lifted);
                if pose.rows[1][3] == 1. {
                    tucked = true;
                    let height = if kind == CAT { 0.241 } else { 0.322 };
                    // The ground slopes down behind the tucked feet.
                    let ground = -0.153 * 0.066;
                    assert!((pose.rows[1][1] + height - ground).abs() < 0.001);
                    for pad in &pose.contacts[2..] {
                        assert!(pad[0].abs() < 0.042 && pad[3] > 0.99);
                    }
                }
            }
            assert!(tucked && motion.sit == 0.);
            assert!(worst < 0.001, "{kind} {fps}Hz slid {worst} m");
            assert_eq!(swings, [0, 0, 2, 2]);
            assert_eq!(off, 1);
        }
    }
}

#[test]
fn a_seated_tail_stays_on_the_chosen_side_until_the_paws_are_clear() {
    for kind in [DOG, CAT] {
        for grade in [Vec2::new(-0.73, -0.41), Vec2::new(0.71, 0.42)] {
            let breed = Breed(kind);
            let mut animal = Motion::new(breed, 55);
            let mut sat = false;
            for frame in 0..=425 {
                // Change the support under the paws after the curl has
                // formed. The tail must unwind on the same side.
                let side = if frame < 300 { grade.y } else { -grade.y };
                let pose = animal.sample(ground_stride(1. / 30., 0., Root::default()), |p| {
                    Some(p.x * grade.x + p.y * side)
                });
                check_legs(&pose, breed);
                let plane = pose.rows[3][1];
                assert!(plane.is_normal());
                if pose.rows[1][3] > 0. {
                    assert_eq!(plane < 0., grade.y < 0.);
                }
                if frame == 180 {
                    sat = pose.rows[1][3] == 1.;
                    let [x, z, lower, weight] = pose.ground.floor;
                    assert!(grade.abs_diff_eq(Vec2::new(x, z), 0.001));
                    assert_eq!([lower, weight], [1., 1.]);
                    for [_, _, z, radius] in pose.ground.brush {
                        assert!(radius > 0. && z.signum() == grade.y.signum());
                    }
                    // Decode the two support directions as the shader
                    // does. The sign carries the side of the fold.
                    let bits = plane.abs().to_bits() - 0x2000_0000;
                    let slope = |shift: u32| ((bits >> shift) & 1023) as f32 / 512. - 1.;
                    assert!(Vec2::new(slope(10), slope(20)).abs_diff_eq(grade, 0.001));
                }
            }
            assert!(sat && animal.sit == 0.);
        }
    }
}

#[test]
fn walking_out_of_a_sit_releases_each_pad_before_it_moves() {
    for kind in [DOG, CAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            for delay in [0.21, 0.55, 1.2] {
                let mut motion = Motion::new(breed, 11);
                motion.rest = if kind == DOG { 3.8 } else { 2.5 };
                let mut root = Root::default();
                let mut last = [None; 4];
                let mut worst = 0f32;
                let mut nearest = 1f32;
                let mut swing_speed = 0f32;
                for frame in 0..fps * 3 {
                    let t = frame as f32 * dt - delay - 0.1;
                    let speed = (t * 23.).clamp(0., 4.4);
                    root.xy.x += f64::from(dt * speed);
                    let pose = motion.sample(ground_stride(dt, speed, root), |_| Some(0.));
                    for i in 0..2 {
                        nearest = nearest.min(pose.contacts[i][0] - pose.contacts[i + 2][0]);
                    }
                    for (i, [x, _, z, load]) in pose.contacts.into_iter().enumerate() {
                        let position = Vec2::new(x, z) * breed.scale() + root.xy.as_vec2();
                        if let Some((previous, weight)) = last[i] {
                            let delta = position.distance(previous);
                            if weight >= 0.98 && load >= 0.98 {
                                worst = worst.max(delta);
                            }
                            if (0. ..0.27).contains(&t) {
                                swing_speed = swing_speed.max(delta / dt);
                            }
                        }
                        last[i] = Some((position, load));
                    }
                }
                // Peak swing may exceed running speed, but the first
                // stride mustn't teleport a foot between two poses.
                assert!(
                    nearest > 0.13 && worst < 0.001 && swing_speed < 12.5,
                    "{kind}, {fps}, {delay}: clearance {nearest}, slip {worst}, peak {swing_speed} m/s"
                );
            }
        }
    }
}

#[test]
fn a_climb_rotates_the_shoulders_and_pelvis_without_stretching_the_back() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        let neck = Vec2::from(breed.head_bind()[0]);
        let [x, y, _, _] = breed.tail()[0];
        let tail = Vec2::new(x, y);
        let length = neck.distance(tail);
        for rise in [-0.27, -0.18, 0., 0.18, 0.27] {
            let back = Back::new(breed, rise, 0., 0.);
            let high = neck + back.shift(neck, true) + rise * Vec2::Y;
            let low = tail + back.shift(tail, false);
            assert!((high.distance(low) - length).abs() < 1e-6);
            assert!((high.y - low.y - (neck.y - tail.y)) * rise >= 0.);
            if rise == 0. {
                assert_eq!(high, neck);
                assert_eq!(low, tail);
            }
        }
        // Sitting has its own shorter, rounded spine.
        let seated = Back::new(breed, 0., -0.321, 1.);
        assert_eq!(seated.shift(neck, true), Vec2::ZERO);
        assert_eq!(seated.shift(tail, false), Vec2::ZERO);
    }
}

#[test]
fn a_steep_bank_moves_the_feet_farther_than_the_spine() {
    for kind in [DOG, CAT, GOAT] {
        let mut m = Motion::new(Breed(kind), 17);
        let pose = m.sample(
            Stride {
                dt: 1. / 30.,
                speed: 0.,
                level: 1,
                state: 0,
                guarding: true,
                swimming: false,
                descent: 0.,
                exposure: wet::Exposure {
                    rain: 1.,
                    depth: 0.,
                },
                reduced: true,
                owner: glam::Vec3::ZERO,
                root: Root::default(),
            },
            |p| Some(if p.x > 0. { 0.209 } else { -0.227 }),
        );
        check_legs(&pose, m.breed);
        let [front, rear, _, _] = pose.rows[1];
        assert!((front - rear).abs() <= 0.232);
        for (i, contact) in pose.contacts.iter().enumerate() {
            let floor = if i < 2 { 0.209 } else { -0.227 };
            let rest = m.breed.leg(i >= 2)[3][1];
            assert!((contact[1] - floor).abs() < 1e-6);
            assert!((pose.rows[5 + 2 * i][3] - rest - floor).abs() < 1e-6);
        }
        assert!((1.0..1.5).contains(&pose.rows[3][3]));
    }
}

#[test]
fn a_drop_tucks_the_hind_legs_then_releases_footprints_on_landing() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let mut motion = Motion::new(breed, 11);
            let dt = 1. / fps as f32;
            let mut events = 0;
            for i in 0..fps {
                let t = i as f32 * dt;
                let root = Root {
                    xy: glam::DVec2::X * f64::from(4.5 * t),
                    ..Root::default()
                };
                let mut stride = ground_stride(dt, 4.5, root);
                let fall = t - 0.25;
                if fall >= 0. {
                    stride.descent = (0.72 + 0.82 * fall
                        - 0.5 * game_sim::mobpit::GRAVITY * fall * fall)
                        .max(0.);
                }
                let gap = stride.descent;
                let pose = motion.sample(stride, |_| Some(-gap / breed.scale()));
                check_legs(&pose, breed);
                assert_eq!(pose.ground.floor[3], f32::from(gap == 0.));
                if gap > 0. {
                    assert!(pose.contacts.iter().all(|p| p[3] == 0.));
                    assert!(!pose.landed.contains(&true));
                    if gap > 0.42 {
                        assert!(pose.rows[9][3] > pose.rows[5][3]);
                    }
                } else if fall > 0. {
                    for (j, mark) in pose.landed.iter().enumerate() {
                        if *mark {
                            assert!(pose.contacts[j][3] > 0.99);
                            events += 1;
                        }
                    }
                }
            }
            assert!(events >= 4);
        }
    }
}

#[test]
fn a_running_paw_folds_over_a_shelf_without_inverting_the_leg() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            for direction in [-1., 1.] {
                let mut motion = Motion::new(breed, 13);
                let mut highest = 0f32;
                for i in 0..fps {
                    let t = i as f32 * dt;
                    let root = Root {
                        xy: glam::DVec2::X * f64::from(4.7 * t),
                        ..Root::default()
                    };
                    let pose = motion.sample(ground_stride(dt, 4.7, root), |p| {
                        // One side of the path rises before the other.
                        let ahead = 4.7 * (t - 0.5) / breed.scale() + p.x + 1.14 * p.y;
                        Some((direction * ahead * 0.72).clamp(-0.12, 0.32))
                    });
                    check_legs(&pose, breed);
                    for (i, [_, h, _, _]) in pose.contacts.iter().copied().enumerate() {
                        let toe = breed.leg(i >= 2)[3][1];
                        let arc = pose.rows[5 + 2 * i][3] - toe - h;
                        assert!(arc >= -1e-6);
                        highest = highest.max(arc);
                    }
                }
                assert!(highest > 0.12);
            }
        }
    }
}

#[test]
fn goat_grazes_just_above_the_grass_on_a_grade() {
    let breed = Breed(GOAT);
    let skull = Vec2::from(breed.head_bind()[1]);
    for grade in [-0.17, 0., 0.22] {
        let mut m = Motion::new(breed, 91);
        let height = |p: Vec2| grade * (p.x - 0.22) + p.y * 0.055;
        for tick in 0..480 {
            let pose = m.sample(
                Stride {
                    dt: 1. / 60.,
                    speed: 0.,
                    level: 1,
                    state: 0,
                    guarding: false,
                    swimming: false,
                    descent: 0.,
                    exposure: wet::Exposure::default(),
                    reduced: false,
                    owner: glam::Vec3::ZERO,
                    root: Root {
                        xy: glam::DVec2::ZERO,
                        heading: 0.,
                    },
                },
                |p| Some(height(p)),
            );
            let [x, y, z] = pose.landmark(breed, GOAT_NOSE - skull);
            let gap = y - height(Vec2::new(x, z));
            assert!(
                gap > 0.02,
                "grade={grade} tick={tick}: muzzle inside floor at {gap}"
            );
            if tick > 310 {
                assert!(
                    gap < 0.146,
                    "grade={grade} tick={tick}: muzzle {gap} above pasture"
                );
            }
        }
    }
}

#[test]
fn sprint_and_braking_do_not_cross_the_paws_or_drag_a_landing() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut motion = Motion::new(breed, 7);
            let mut root = Root::default();
            let mut last = [None; 4];
            let mut contact_frames = [0; 4];
            let mut worst: f64 = 0.;
            let mut when = (0, 0);
            let mut clearance = f32::MAX;
            let mut airborne = 0;
            for frame in 0..fps * 7 {
                let t = frame as f32 * dt;
                let speed = 4.4 * ease(0., 0.68, t) * ease(5.4, 4.88, t)
                    + 2.28 * ease(1.87, 2.22, t) * ease(3.13, 2.74, t);
                root.heading = 0.77 * ease(1.93, 2.46, t) - 1.42 * ease(3.26, 4.08, t);
                let axis = Vec2::from_angle(root.heading);
                root.xy += (axis * speed * dt).as_dvec2();
                let pose = motion.sample(ground_stride(dt, speed, root), |_| Some(0.));
                for i in 0..2 {
                    clearance = clearance.min(pose.contacts[i][0] - pose.contacts[i + 2][0]);
                }
                let mut grounded = false;
                for (i, [x, _, z, load]) in pose.contacts.into_iter().enumerate() {
                    let world = root.xy
                        + (axis.rotate(Vec2::new(x - 0.014, -z)) * breed.scale()).as_dvec2();
                    if load >= 0.98 {
                        if let Some(prev) = last[i] {
                            if world.distance(prev) > worst {
                                worst = world.distance(prev);
                                when = (frame, i);
                            }
                        }
                        last[i] = Some(world);
                        grounded = true;
                        if speed > 3. {
                            contact_frames[i] += 1;
                        }
                    } else {
                        last[i] = None;
                    }
                }
                if !grounded {
                    airborne += 1;
                }
            }
            assert!(clearance >= 0.134, "{kind} {fps}: clearance {clearance}");
            assert!(worst < 0.001, "{kind} {fps}: slipped {worst} m at {when:?}");
            // Enforce contact time too, to catch a foot hanging in
            // the air throughout stance even when slip looks good.
            assert!(
                contact_frames.into_iter().all(|n| n >= fps),
                "{kind} {fps}: {contact_frames:?}"
            );
            assert!(
                airborne < fps,
                "{kind} {fps}: {airborne} frames with all four feet up"
            );
        }
    }
}

#[test]
fn flat_stance_cancels_forward_translation_and_swings_clear() {
    for (length, stance) in [(0.79, 0.59), (1.3, 0.45), (1.72, 0.333)] {
        let start = pad(0., length, stance, 0.19);
        for i in 1..100 {
            let phase = i as f32 / 100.;
            let foot = pad(phase, length, stance, 0.19);
            if phase <= stance {
                assert!((phase * length + foot[0] - start[0]).abs() < 1e-5);
                assert!(foot[1] < 1e-5);
            } else {
                assert!(foot[1] > 0.);
            }
        }
    }
}

#[test]
fn full_strides_rest_and_swimming_keep_all_four_pads_above_support() {
    for kind in [DOG, CAT, GOAT] {
        let mut m = Motion::new(Breed(kind), 1);
        for (speed, water, action) in [
            (0., false, 0),
            (1.2, false, 0),
            (4.7, false, 0),
            (1.4, true, 0),
            (16., false, CHARGE),
            (7.2, false, POUNCE),
            (0., false, GUARD),
        ] {
            for frame in 0..240 {
                let ground = if water { 0. } else { 0.024 };
                let state = if action == 0 {
                    0
                } else {
                    (action << 5) | (FLIGHT - frame % FLIGHT)
                };
                let pose = m.sample(
                    Stride {
                        dt: 1. / 30.,
                        speed,
                        level: 2,
                        state,
                        guarding: action == GUARD,
                        swimming: water,
                        descent: 0.,
                        exposure: wet::Exposure::default(),
                        reduced: false,
                        owner: glam::Vec3::ZERO,
                        root: Root {
                            xy: glam::DVec2::new(f64::from(frame) * f64::from(speed) / 30., 0.),
                            heading: 0.,
                        },
                    },
                    |_| Some(ground),
                );
                assert!(pose.rows.iter().flatten().all(|v| v.is_finite()));
                check_legs(&pose, m.breed);
                assert!((0.0..=1.).contains(&pose.progress));
                if state & 31 == FLIGHT / 2 {
                    assert_eq!(pose.progress, 0.5);
                }
                let [eye, height, yaw] = pose.face(m.breed);
                assert!(eye > 0.08 && height > 0.01 && yaw.abs() < 0.12);
                for (i, contact) in pose.contacts.iter().enumerate() {
                    let h = contact[1];
                    let rest = m.breed.leg(i >= 2)[3][1];
                    assert!(pose.rows[5 + i * 2][3] + 1e-5 >= h + rest);
                }
            }
        }
    }
}
#[test]
fn attack_feet_land_and_hold_through_the_impact_and_pivot() {
    use game_sim::mobpit::companion::STRIKE;
    for (kind, action) in [
        (DOG, STRIKE),
        (GOAT, STRIKE),
        (GOAT, CHARGE),
        (CAT, STRIKE),
        (CAT, POUNCE),
    ] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut motion = Motion::new(breed, 3);
            let mut last = [None; 4];
            let mut landed = [false; 4];
            let mut points = 0;
            for frame in 0..fps {
                let tick = frame * 30 / fps;
                let t = frame as f32 * dt;
                let state = (action << 5) | (FLIGHT - tick as u8);
                let turn = 8. * (t - 0.6).clamp(0., 0.35);
                // Stop on the hit at half a second and turn
                // toward the owner as the attack winds down.
                let speed = if tick < 15 { 6.2 } else { 0. };
                let root = Root {
                    heading: turn + 0.4 * t.min(0.5),
                    xy: Vec2::new(6.2, 0.57).as_dvec2() * f64::from(t.min(0.5)),
                };
                let p = motion.sample(
                    Stride {
                        state,
                        ..ground_stride(dt, speed, root)
                    },
                    |_| Some(0.),
                );
                if action == POUNCE && (0.16..0.39).contains(&t) {
                    assert_eq!(p.ground.floor[3], 0.);
                } else if frame == fps / 2 {
                    assert_eq!(p.ground.floor[3], 1.);
                }
                for (i, [x, _, z, w]) in p.contacts.into_iter().enumerate() {
                    let local = Vec2::new(x - 0.014, -z);
                    let pos = root.xy
                        + (Vec2::from_angle(root.heading).rotate(local) * breed.scale()).as_dvec2();
                    if w >= 0.98 {
                        if frame == fps / 2 {
                            landed[i] = true;
                        }
                        if let Some(prev) = last[i] {
                            assert!(
                                pos.distance(prev) < 0.001,
                                "foot {i} slid on frame {frame} ({kind}, {action}, {fps} Hz)"
                            );
                            points += 1;
                        }
                        last[i] = Some(pos);
                    } else {
                        last[i] = None;
                    }
                }
            }
            assert!(points > fps / 3, "too few loaded frames");
            match (kind, action) {
                (CAT, POUNCE) => assert_eq!(landed, [true, true, false, false]),
                (CAT, STRIKE) => assert!(!landed[0] && landed[2] && landed[3]),
                _ => assert_eq!(landed, [true; 4]),
            }
        }
    }
}
#[test]
fn turning_in_place_and_stepping_sideways_keep_the_stance_under_the_body() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            for (turn, side, back) in [
                (9., 0., 0.),
                (7.8, 0., 0.),
                (-6., 0., 0.),
                (0., 1.1, 0.),
                (0., -1.4, 0.),
                (0., 0., -1.1),
            ] {
                let mut motion = Motion::new(breed, 7);
                let mut previous = [None; 4];
                let mut worst = 0f64;
                let mut reach = 0f32;
                let mut both = 0;
                let mut down = [0; 4];
                for frame in 0..fps {
                    let t = frame as f32 * dt;
                    let root = Root {
                        heading: t * turn,
                        xy: Vec2::new(back * t, side * t).as_dvec2(),
                    };
                    let axis = Vec2::from_angle(root.heading);
                    let p = motion.sample(ground_stride(dt, side.abs() + back.abs(), root), |_| {
                        Some(0.)
                    });
                    let mut planted = 0;
                    for (i, [x, _, z, w]) in p.contacts.into_iter().enumerate() {
                        let local = Vec2::new(x - 0.014, -z);
                        let at = root.xy + (axis.rotate(local) * breed.scale()).as_dvec2();
                        if turn != 0. || side != 0. {
                            reach = reach.max((local.x - breed.leg(i >= 2)[3][0]).abs());
                        }
                        if w >= 0.98 {
                            planted += 1;
                            down[i] += 1;
                            if let Some(last) = previous[i] {
                                worst = worst.max(at.distance(last));
                            }
                            previous[i] = Some(at);
                        } else {
                            previous[i] = None;
                        }
                    }
                    if planted >= 2 {
                        both += 1;
                    }
                }
                let case = (kind, fps, turn, side, back);
                assert!(worst < 0.001, "{case:?} slipped {worst} m");
                assert!(reach < 0.15, "{case:?} reached {reach} m forward");
                assert!(
                    both * 10 >= 6 * fps,
                    "{case:?} balanced for only {both} frames"
                );
                assert!(
                    down.iter().all(|&n| n * 4 >= fps),
                    "{case:?} stance {down:?}"
                );
            }
        }
    }
}
#[test]
fn planted_pads_hold_the_trail_through_turns_and_changes_of_speed() {
    for kind in [DOG, CAT, GOAT] {
        let breed = Breed(kind);
        for fps in [30, 60, 120] {
            let dt = 1. / fps as f32;
            let mut motion = Motion::new(breed, kind);
            let mut root = Root::default();
            let mut last = [None; 4];
            let mut slips = Vec::new();
            for frame in 0..fps * 8 {
                let t = frame as f32 * dt;
                let speed = (1.06 + 0.48 * (t * 1.83).sin()) * ease(7.15, 6.55, t);
                root.heading = (t * 0.74).sin() * 0.38;
                let axis = Vec2::from_angle(root.heading);
                root.xy += (axis * dt * speed).as_dvec2();
                let pose = motion.sample(ground_stride(dt, speed, root), |at| {
                    Some(0.22 * at.x + 0.13 * at.y)
                });
                for (i, contact) in pose.contacts.into_iter().enumerate() {
                    let [x, y, z, load] = contact;
                    let foot = Vec2::new(x - 0.014, -z);
                    let at = (axis.rotate(foot) * breed.scale()).as_dvec2() + root.xy;
                    if load == 1. {
                        assert!((y - (0.22 * foot.x - 0.13 * foot.y)).abs() < 1e-5);
                        assert!((pose.rows[12 + i][1] - 0.22).abs() < 1e-5);
                        if let Some(prev) = last[i] {
                            slips.push(at.distance(prev));
                        }
                        last[i] = Some(at);
                    } else {
                        last[i] = None;
                    }
                }
            }
            slips.sort_by(f64::total_cmp);
            assert!(
                slips.len() > fps as usize * 12,
                "{kind} {fps} total {}",
                slips.len()
            );
            let worst = slips[slips.len() - 1];
            let p95 = slips[slips.len() * 95 / 100];
            assert!(
                p95 < 0.0001 && worst < 0.001,
                "kind {kind} at {fps} fps, stance slip p95={p95:.6} worst={worst:.6}"
            );
        }
    }
}
