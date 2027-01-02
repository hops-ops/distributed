use super::*;
use crate::rig_fixture::{hand, player};
use game_sim::mobpit::sparring::{Mode, DOWN, GRAB, GUARD, HEAVY, LIGHT, UP};

pub(super) fn rig<'a>(name: &str, bones: &'a (Rig, V, [Leg; 2])) -> Body<'a> {
    let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let data: serde_json::Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
    let offset = |part: &str| {
        let node = data["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == part)
            .unwrap();
        V::from_array(std::array::from_fn(|i| {
            node["translation"][i].as_f64().unwrap()
        }))
    };
    Body {
        arms: &bones.0,
        rest: bones.1,
        legs: [&bones.2[0], &bones.2[1]],
        neck: offset("neck"),
        head: offset("head"),
    }
}

// Measure the bones after the full pose pass, independently of the contact solver.
fn arm_points(body: &Body<'_>, pose: &Pose, side: usize) -> [V; 3] {
    let frame = &pose.frame;
    let (wrist, turn) = hand(body.arms, side, frame, body.rest + frame.hips);
    let fore = turn * frame.q[9 + 4 * side].inverse();
    let mut grip = body.arms.knuckle;
    if side == 1 {
        grip.x = -grip.x;
    }
    [
        wrist - fore * body.arms.fore[side],
        wrist,
        wrist + turn * grip,
    ]
}

#[test]
fn a_throw_keeps_the_sleeve_and_waist_through_the_lift() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for lead in 0..2 {
            for (key, action) in [(HEAVY, Action::Shoulder), (UP | LIGHT, Action::Hip)] {
                let mut d = Director::default();
                let mut b = Bout::new(Mode::Versus);
                let mut samples = 0;
                let mut previous: Option<[V; 4]> = None;
                for tick in 0..65 {
                    let mut keys = [0; 2];
                    keys[lead] = match tick {
                        0 => GRAB,
                        30 => key,
                        _ => 0,
                    };
                    d.step(&bank, &mut b, &rigs, keys);
                    let p = b.players[lead];
                    if p.action != action || !(6..=32).contains(&p.age) {
                        continue;
                    }
                    for alpha in [0., 0.5] {
                        let poses = d.sample(&bank, &b, &rigs, alpha);
                        let [re, rw, wrap] = arm_points(&rigs[lead], &poses[lead], 0);
                        let [le, lw, pull] = arm_points(&rigs[lead], &poses[lead], 1);
                        let current = [re, rw, le, lw];
                        // A grip can be on target yet snap to the wrong side on release.
                        if let Some(last) = previous {
                            for (a, b) in current.into_iter().zip(last) {
                                assert!(a.distance(b) < 0.18, "{action:?} arm jump at {tick}");
                            }
                        }
                        previous = Some(current);
                        if !(13..=21).contains(&p.age) {
                            continue;
                        }
                        let grip = poses[lead].hands[1];
                        assert!(grip.wrap > 0.9);
                        let finger = |name| {
                            grip.finger(
                                name,
                                Q::IDENTITY,
                                Q::from_rotation_z(1.),
                                Q::from_rotation_z(1.4),
                            )
                        };
                        let middle = finger("left_hand_middle_2");
                        assert!(middle.is_normalized());
                        assert!(middle.angle_between(finger("left_hand_pinky_2")) > 0.001);
                        let partner = 1 - lead;
                        let [elbow, wrist, _] = arm_points(&rigs[partner], &poses[partner], 0);
                        let sleeve = pull.distance(elbow.lerp(wrist, 0.7));
                        assert!(
                            (0.035..0.08).contains(&sleeve),
                            "{action:?} sleeve {sleeve}"
                        );
                        if action == Action::Hip {
                            let f = poses[partner].frame;
                            let hand = f.q[0].inverse() * (wrap - rigs[partner].rest - f.hips);
                            assert!((0.166..0.22).contains(&hand.x), "waist side {hand:?}");
                            assert!((0.10..0.19).contains(&hand.y), "waist height {hand:?}");
                        }
                        samples += 1;
                    }
                }
                assert_eq!(samples, 18);
            }
        }
    }
}

#[test]
fn fitted_contacts_and_landings_on_both_casts() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    let mut largest: f64 = 0.;
    let mut step: f64 = 0.;
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for (entry, choice, bridge) in [
            (LIGHT, 0, false),
            (LIGHT | DOWN, 0, false),
            (HEAVY, 0, false),
            (HEAVY | DOWN, 0, false),
            (GRAB, LIGHT, false),
            (GRAB, LIGHT | UP, false),
            (GRAB, HEAVY, false),
            (GRAB, HEAVY | UP, false),
            (GRAB, HEAVY | DOWN, false),
            (GRAB | DOWN, 0, true),
            (GRAB | DOWN, GUARD, false),
            (GRAB | DOWN, 0, false),
            (GRAB | DOWN, LIGHT, false),
        ] {
            let mut d = Director::default();
            let mut b = Bout::new(Mode::Versus);
            let mut previous = d.sample(&bank, &b, &rigs, 0.);
            let mut scored = false;
            for tick in 0..170 {
                let first = match tick {
                    0 => entry,
                    1..=44 if entry == LIGHT => LIGHT,
                    30 if entry == GRAB => choice,
                    73 if entry == GRAB | DOWN && choice == LIGHT => LIGHT,
                    _ => 0,
                };
                d.step(
                    &bank,
                    &mut b,
                    &rigs,
                    [
                        first,
                        if bridge && tick == 75 {
                            GRAB
                        } else if choice == GUARD && tick == 10 {
                            GUARD
                        } else {
                            0
                        },
                    ],
                );
                for alpha in [0., 0.5] {
                    let poses = d.sample(&bank, &b, &rigs, alpha);
                    if b.exchange.is_some() {
                        let heads = [0, 1].map(|i| rigs[i].head_point(&poses[i]));
                        assert!(heads[0].distance(heads[1]) >= 0.174);
                    }
                    for i in 0..2 {
                        let frame = poses[i].frame;
                        assert!(frame.q.iter().all(|q| q.is_normalized()));
                        assert!(poses[i].soles.iter().all(|v| v.y >= -0.0001));
                        assert!(rigs[i].head_point(&poses[i]).y >= 0.094);
                        if b.players[i].action == Action::Rise {
                            for side in 0..2 {
                                let [elbow, wrist, _] = arm_points(&rigs[i], &poses[i], side);
                                assert!(elbow.y >= 0.049, "get-up elbow height {}", elbow.y);
                                assert!(wrist.y >= 0.04, "get-up wrist height {}", wrist.y);
                            }
                        }
                        let delta = frame.hips.distance(previous[i].frame.hips);
                        step = step.max(delta);
                    }
                    previous = poses;
                    if b.feedback.tick != b.tick || alpha != 0. {
                        continue;
                    }
                    let side = match b.feedback.action {
                        Action::Jab | Action::Hook | Action::BodyShot => 1,
                        Action::Cross | Action::Uppercut | Action::Ground => 0,
                        _ => {
                            scored |= b.feedback.points > 0;
                            continue;
                        }
                    };
                    let [elbow, wrist, knuckle] = arm_points(&rigs[0], &poses[0], side);
                    if b.feedback.action != Action::Ground {
                        let kink = (wrist - elbow).angle_between(knuckle - wrist).to_degrees();
                        assert!(
                            kink < 12.,
                            "{:?} bent the striking wrist by {kink}°",
                            b.feedback.action
                        );
                    }
                    let target = match b.feedback.action {
                        Action::BodyShot => rigs[1].ribs(&poses[1], 1.),
                        Action::Ground => rigs[1].head_point(&poses[1]) + V::new(0., 0.107, -0.042),
                        _ => rigs[1].head_point(&poses[1]) + V::new(0., 0.012, -0.097),
                    };
                    let miss = knuckle.distance(target);
                    assert!(
                        miss < 0.05,
                        "{:?} contact missed by {miss}",
                        b.feedback.action
                    );
                    largest = largest.max(miss);
                    scored = true;
                }
            }
            assert!(scored);
            assert!(b.exchange.is_none());
        }
    }
    assert!(largest < 0.05, "knuckle cue error {largest}");
    assert!(step < 0.17, "hip step {step}");
}

#[test]
fn idle_guard_keeps_both_pairs_of_shoes_on_the_mat() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    let rigs = [rig("kael", &k), rig("lyra", &l)];
    let mut d = Director::default();
    let mut b = Bout::new(Mode::Practice);
    let frames = d.sample(&bank, &b, &rigs, 0.);
    for _ in 0..130 {
        d.step(&bank, &mut b, &rigs, [0, 0]);
        let next = d.sample(&bank, &b, &rigs, 0.);
        for i in 0..2 {
            for foot in 0..2 {
                let v = next[i].soles[foot];
                assert!(v.y.abs() < 0.002, "{i} foot {foot} height {}", v.y);
                assert!(
                    v.distance(frames[i].soles[foot]) < 0.008,
                    "{i} foot {foot} moved {v:?} from {:?}",
                    frames[i].soles[foot]
                );
            }
        }
    }
}

#[test]
fn a_shot_at_either_edge_keeps_the_pair_on_the_mat_through_recovery() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    let rigs = [rig("kael", &k), rig("lyra", &l)];
    for sign in [-1, 1] {
        for follow in [[LIGHT, 0], [0, GRAB], [0, 0], [GRAB, 0]] {
            let mut b = Bout::new(Mode::Versus);
            let mut d = Director::default();
            b.players[0].x = 1810 * sign;
            b.players[1].x = 2750 * sign;
            let mut old = d.sample(&bank, &b, &rigs, 0.);
            let mut far = 0_f64;
            let mut jump = 0_f64;
            for tick in 0..173 {
                let keys = match tick {
                    0 => [GRAB | DOWN, 0],
                    73 => follow,
                    _ => [0, 0],
                };
                d.step(&bank, &mut b, &rigs, keys);
                for a in [0., 0.5] {
                    let poses = d.sample(&bank, &b, &rigs, a);
                    for i in 0..2 {
                        let z = poses[i].frame.hips.z;
                        far = far.max(z.abs());
                        jump = jump.max((z - old[i].frame.hips.z).abs());
                    }
                    old = poses;
                }
            }
            assert!(far < 3., "hip left mat at {far}, largest step {jump}");
            assert!(jump < 0.17, "hip step at edge {jump}");
            assert!(b.exchange.is_none());
        }
    }
}

#[test]
fn striking_hands_use_the_unarmed_fist_and_release_into_grappling() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let mut fighter = Bout::new(Mode::Versus).players[0];
    let fist = Q::from_rotation_z(1.65);
    let hilt = Q::from_rotation_z(1.3);
    let check = |hand: Hand| {
        assert!(
            hand.finger("right_hand_middle_2", Q::IDENTITY, hilt, fist)
                .angle_between(Q::from_rotation_z(98_f64.to_radians()))
                < 1e-6
        );
    };
    for action in [
        Action::Ready,
        Action::Cover,
        Action::Lift,
        Action::Jab,
        Action::Cross,
        Action::Hook,
        Action::Uppercut,
        Action::BodyShot,
        Action::Slip,
    ] {
        fighter.action = action;
        for t in [0., f64::from(action.contact().unwrap_or(1))] {
            for hand in standing(&bank, &fighter, 1., t).hands {
                check(hand);
            }
        }
    }
    let mut bout = Bout::new(Mode::Versus);
    for tick in 0..85 {
        bout.step([
            match tick {
                0 => GRAB | DOWN,
                73 => LIGHT,
                _ => 0,
            },
            0,
        ]);
    }
    let pair = bout.exchange.unwrap();
    assert_eq!(pair.action, Action::Ground);
    let top = paired(&bank, pair, pair.lead, 10.);
    check(top.hands[0]);
    assert_eq!(top.hands[1].fist, 0.);
    let clinch = paired(
        &bank,
        Exchange {
            action: Action::Clinch,
            ..pair
        },
        pair.lead,
        10.,
    );
    assert!(clinch.hands.iter().all(|h| h.fist == 0.));
    let weapon = Hand::new(1.).finger("right_hand_middle_2", Q::IDENTITY, hilt, fist);
    assert!(weapon.angle_between(hilt) < 1e-6);
    let grip = Hand::weapon();
    for digit in ["index", "middle", "ring", "pinky", "thumb"] {
        for side in ["right", "left"] {
            for joint in 1..=3 {
                let name = format!("{side}_hand_{digit}_{joint}");
                let actual = grip.finger(&name, Q::IDENTITY, hilt, fist);
                assert!(actual.is_normalized());
                assert!(
                    actual.angle_between(Q::IDENTITY) > 0.1,
                    "{name} stayed open"
                );
            }
        }
    }
}

#[test]
fn weapon_grips_follow_both_vesper_hand_skeletons() {
    fn closest(a: V, b: V, p: V) -> f64 {
        let axis = b - a;
        (a + axis * ((p - a).dot(axis) / axis.length_squared().max(1e-12)).clamp(0., 1.) - p)
            .length()
    }
    for name in ["kael", "lyra"] {
        let digits = crate::rig_fixture::finger_digits(name);
        for side in 0..2 {
            let i = side * 5;
            let palm = digits[i + 2].offsets[0].normalize();
            let edge = digits[i + 1].offsets[0] - digits[i + 4].offsets[0];
            let edge = (edge - palm * edge.dot(palm)).normalize();
            let normal = palm.cross(edge) * if side == 0 { 1. } else { -1. };
            let to_palm = |v: V| V::new(v.dot(palm), v.dot(edge), v.dot(normal));
            let points = digits[i..i + 5]
                .iter()
                .map(|digit| {
                    assert_eq!(digit.side, side);
                    assert!(digit.names[0].ends_with("_1"));
                    let q = digit.rotations(Hand::weapon(), 0.);
                    let later = digit.rotations(Hand::weapon(), 1.37);
                    assert!(q.iter().all(|q| q.is_normalized()));
                    assert!(q
                        .into_iter()
                        .zip(later)
                        .all(|(a, b)| a.angle_between(b) < 1e-6));
                    let mut turn = Q::IDENTITY;
                    let mut at = V::ZERO;
                    std::array::from_fn::<_, 4, _>(|n| {
                        at += turn * digit.offsets[n];
                        turn *= q[n];
                        to_palm(at)
                    })
                })
                .collect::<Vec<_>>();
            if side == 0 {
                // Project each finger segment onto the plane normal to
                // the actual tilted 19 mm leather cylinder.
                let bones = player(name);
                let (shift, turn) = sword_mount(&bones.0);
                let center = to_palm(shift + turn * (palm * 0.071 - normal * 0.034));
                let axis = to_palm(turn * edge);
                let radial = |v: V| (v - center) - axis * (v - center).dot(axis);
                for (d, p) in points.iter().enumerate() {
                    for segment in p.windows(2) {
                        let distance = closest(radial(segment[0]), radial(segment[1]), V::ZERO);
                        assert!(
                            distance > 0.021,
                            "{name} right digit {d} entered the hilt at {distance}"
                        );
                    }
                    assert!(
                        radial(p[3]).length() < 0.05,
                        "{name} right digit {d} missed the hilt"
                    );
                }
            } else {
                // The forward shield bracket passes across the palm and
                // the rear one loops around the load-bearing forearm.
                let bones = player(name);
                let body = rig(name, &bones);
                let r = body.arms;
                let fore = r.fore[1];
                let y = fore.normalize();
                let z = fore.cross(r.upper[1]).normalize();
                let x = y.cross(z);
                let elbow = body.rest + r.chain[1].iter().copied().sum::<V>() + r.upper[1];
                let (shift, turn) = shield_mount(r);
                let mounted = |p: V| {
                    let mut vertex = (elbow + fore * 0.57 + p).to_array().map(|x| x as f32);
                    fit_straps(&body, &mut vertex);
                    shift + turn * (V::from_array(vertex.map(f64::from)) - elbow)
                };
                let [a, b] = [-1., 1.]
                    .map(|s| to_palm(mounted(x * (s * 0.064) - y * 0.058 + z * 0.130) - fore));
                let axis = (b - a).normalize();
                let radial = |p: V| (p - a) - axis * (p - a).dot(axis);
                for (d, finger) in points.iter().enumerate() {
                    let distance = finger
                        .windows(2)
                        .map(|w| closest(radial(w[0]), radial(w[1]), V::ZERO))
                        .fold(f64::INFINITY, f64::min);
                    assert!(
                        (0.014..0.023).contains(&distance),
                        "{name} left digit {d}, shield grip distance {distance}"
                    );
                }
                let cuff = mounted(y * 0.058 + z * 0.130);
                assert!((-0.055..-0.044).contains(&cuff.dot(z)));
                // The fingertips close under the palm.
                for (d, p) in points.iter().enumerate().skip(1) {
                    assert!(p[3].x < p[0].x - 0.018, "{name} left digit {d} not closed");
                    assert!(
                        (-0.035..-0.010).contains(&p[3].z),
                        "{name} left digit {d} not tucked"
                    );
                }
            }
            // The thumb pad approaches the side of the curled index on
            // both models. It neither sticks out nor passes through it.
            let thumb = points[0][3];
            let index = &points[1];
            let opposition = index
                .windows(2)
                .map(|p| closest(p[0], p[1], thumb))
                .fold(f64::INFINITY, f64::min);
            assert!(
                (0.007..0.026).contains(&opposition),
                "{name} side {side} thumb/index gap {opposition}"
            );
        }
    }
}

#[test]
fn shield_mount_keeps_both_straps_and_the_shield_follows_the_forearm() {
    for name in ["kael", "lyra"] {
        let bones = player(name);
        let body = rig(name, &bones);
        let fore = body.arms.fore[1];
        let axis = fore.normalize();
        let normal = fore.cross(body.arms.upper[1]).normalize();
        let (shift, turn) = shield_mount(body.arms);
        // Vesper shield 2's mount is at 157 mm. Its two grip straps
        // are centred at 58 mm on either side of the mount.
        let center = fore * 0.57 + normal * 0.157;
        for side in [-1., 1.] {
            let strap = center + axis * (0.058 * side) - normal * 0.027;
            let reversed = center - axis * (0.058 * side) - normal * 0.027;
            assert!((shift + turn * strap).distance(reversed) < 1e-8);
        }
        for sign in [-1., 1.] {
            let mut pose = Pose::new(Clip::Guard.sample(0.), 1.);
            if sign < 0. {
                pose.turn(PI);
            }
            shield::posture(&body, &mut pose, sign, 1.);
            let a = body.arm(&pose, 1);
            let roll = Q::from_axis_angle(axis, crate::anatomy::roll(pose.frame.q[13], axis));
            let mounted = |v| a.elbow + a.fore * roll * (shift + turn * v);
            let p = shield::panel(&body, &pose);
            assert!(p.center.distance(mounted(center + normal * 0.020)) < 1e-8);
            assert!(p.normal.dot(V::Z * sign) > 0.98 && p.axis.y < -0.8);
            assert!(mounted(center + axis * 0.409).y < mounted(center - axis * 0.329).y);
            // A bend of the wrist must never pivot the strapped panel.
            pose.frame.q[13] = Q::from_axis_angle(axis.any_orthonormal_vector(), 0.63) * roll;
            let flexed = shield::panel(&body, &pose);
            assert!(flexed.center.distance(p.center) < 1e-8);
            assert!(flexed.normal.distance(p.normal) < 1e-8);
        }
    }
}

#[test]
fn a_missed_shield_bash_still_extends_and_fractional_seeks_are_stateless() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let names = ["kael", "lyra"];
    let bones = names.map(player);
    for swap in [false, true] {
        let rigs = [usize::from(swap), usize::from(!swap)].map(|i| rig(names[i], &bones[i]));
        let mut director = Director::default();
        let mut bout = Bout::armed(Mode::Versus);
        bout.players[0].x = -1050;
        bout.players[1].x = 1050;
        let initial = director.sample(&bank, &bout, &rigs, 0.);
        let start = shield::panel(&rigs[0], &initial[0]);
        let cue = Action::Bash.spec(true).contact.unwrap();
        for tick in 0..=cue {
            director.step(
                &bank,
                &mut bout,
                &rigs,
                [if tick == 0 { GRAB } else { 0 }, 0],
            );
            let first = director.sample(&bank, &bout, &rigs, 0.75);
            let _ = director.sample(&bank, &bout, &rigs, 0.12);
            let replay = director.sample(&bank, &bout, &rigs, 0.75);
            for i in 0..2 {
                assert_eq!(first[i].frame.q, replay[i].frame.q);
                assert_eq!(first[i].frame.hips, replay[i].frame.hips);
            }
        }
        assert_eq!(bout.players[0].action, Action::Bash);
        assert_eq!(bout.hit_stop, 0);
        let poses = director.sample(&bank, &bout, &rigs, 0.);
        let end = shield::panel(&rigs[0], &poses[0]);
        assert!(end.center.z > start.center.z + 0.20 && end.normal.z > 0.9);
        assert_eq!(bout.players[1].action, Action::Ready);
    }
}

#[test]
fn a_cut_pivots_on_the_rear_forefoot_and_a_bash_does_not_start_a_walk() {
    // Track a single material point. Testing only the lowest sole height
    // would miss a shoe skating horizontally across the entire mat.
    fn foot(rig: &Body<'_>, pose: &Pose, side: usize) -> (V, f64) {
        let leg = rig.legs[side];
        let k = 14 + 4 * side;
        let q = pose.frame.q;
        let upper = q[0] * q[k];
        let shin = upper * q[k + 1];
        let shoe = shin * q[k + 2];
        let ankle =
            rig.rest + pose.frame.hips + q[0] * leg.socket + upper * leg.thigh + shin * leg.shin;
        let tilt = Q::from_rotation_x(0.1);
        let ball = tilt.inverse() * rig.sole(side, V::ZERO, tilt);
        let heel = ankle + shoe * V::new(0., -leg.rest_ankle(rig.rest).y, -0.055);
        (ankle + shoe * ball, heel.y)
    }

    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let names = ["kael", "lyra"];
    let bones = names.map(player);
    for swap in [0, 1] {
        let rigs = [swap, 1 - swap].map(|i| rig(names[i], &bones[i]));
        for input in [HEAVY, GRAB] {
            let mut bout = Bout::armed(Mode::Versus);
            if input == GRAB {
                bout.players[0].x = -550;
                bout.players[1].x = 550;
            }
            let mut director = Director::default();
            let start = director.sample(&bank, &bout, &rigs, 0.);
            let origin = foot(&rigs[0], &start[0], 0).0;
            let mut prior = [0, 1].map(|s| foot(&rigs[1], &start[1], s).0);
            let mut heel_lift = 0_f64;
            for tick in 0..22 {
                director.step(
                    &bank,
                    &mut bout,
                    &rigs,
                    [if tick == 0 { input } else { 0 }, 0],
                );
                for alpha in [0., 0.25, 0.5, 0.75] {
                    let poses = director.sample(&bank, &bout, &rigs, alpha);
                    if input == HEAVY {
                        let (at, height) = foot(&rigs[0], &poses[0], 0);
                        let skid = (at - origin).with_y(0.).length();
                        assert!(skid < 0.003, "cleave t={tick}+{alpha} skated {skid} m");
                        assert!(poses[0].soles[0].y < 0.003);
                        heel_lift = heel_lift.max(height);
                    }
                    for (s, last) in prior.iter_mut().enumerate() {
                        let now = foot(&rigs[1], &poses[1], s).0;
                        let step = now.distance(*last);
                        assert!(
                            step < 0.035,
                            "defender t={tick}+{alpha} shoe {s} moved {step} m"
                        );
                        *last = now;
                    }
                }
            }
            if input == HEAVY {
                assert!(heel_lift > 0.032, "cleave never pushed off: {heel_lift}");
            }
        }
    }
}

#[test]
fn armed_actions_equip_both_casts_and_fit_contact_surfaces() {
    use game_sim::mobpit::sparring::Equipment;
    let mut maxima = [0_f64; 3];
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for leader in [0, 1] {
            for (m, (action, key)) in [
                (Action::Slash, LIGHT),
                (Action::Cleave, HEAVY),
                (Action::Bash, GRAB),
            ]
            .into_iter()
            .enumerate()
            {
                for block in [false, true] {
                    let mut director = Director::default();
                    let mut bout = Bout::armed(Mode::Versus);
                    if action == Action::Bash {
                        // Start within the new deliberate close-range shield bash distance.
                        bout.players[0].x = -550;
                        bout.players[1].x = 550;
                    }
                    let cue = action.spec(true).contact.unwrap();
                    let mut contacts = 0;
                    let mut prior_tip: Option<[V; 2]> = None;
                    let mut prior_stop = false;
                    let mut previous_hand: Option<Q> = None;
                    let mut previous_pitch = PI;
                    for tick in 0..40 {
                        let mut inputs = [0; 2];
                        if tick == 0 {
                            inputs[leader] = key;
                        }
                        if block && tick > 1 {
                            inputs[1 - leader] = GUARD;
                        }
                        director.step(&bank, &mut bout, &rigs, inputs);
                        let poses = director.sample(&bank, &bout, &rigs, 0.);
                        let mut tips = [V::ZERO; 2];
                        for (i, pose) in poses.iter().enumerate() {
                            assert_eq!(pose.equipment, Equipment::SwordShield);
                            assert!(pose.frame.q.iter().all(|q| q.is_normalized()));
                            assert!(pose.soles.iter().all(|v| v.y >= -0.002));
                            let arm = rigs[i].arm(pose, 0);
                            let (_, edge, hilt) = armed::blade(&rigs[i]);
                            let hilt = arm.hand + arm.wrist * hilt;
                            let direction = arm.wrist * edge;
                            tips[i] = hilt + direction * 0.913;
                            if i == leader {
                                let age = bout.players[i].age;
                                // The hand channel now carries forearm pronation
                                // for the three lower twist helpers. Measure bend
                                // around the hinge separately from that roll.
                                let q = &pose.frame.q;
                                for (base, fore) in
                                    [(7, rigs[i].arms.fore[0]), (11, rigs[i].arms.fore[1])]
                                {
                                    let axis = fore.normalize();
                                    assert!(crate::anatomy::roll(q[base + 1], axis).abs() < 1e-5);
                                    assert!(
                                        crate::anatomy::roll(q[base + 2], axis).abs().to_degrees()
                                            < 107.
                                    );
                                }
                                let axis = rigs[i].arms.fore[0].normalize();
                                let wrist = axis.angle_between(q[9] * axis).to_degrees();
                                assert!(
                                    wrist < 66.,
                                    "{action:?} wrist {wrist} at {tick} block={block}"
                                );
                                if let Some(last) = previous_hand {
                                    let turn = last.angle_between(arm.wrist).to_degrees();
                                    assert!(
                                        turn < 45.,
                                        "{action:?} hand turn {turn} at {tick} block={block}"
                                    );
                                }
                                previous_hand = Some(arm.wrist);
                                if action == Action::Cleave
                                    && bout.players[i].action == action
                                    && (6..=cue).contains(&age)
                                {
                                    let pitch =
                                        direction.y.atan2(direction.z * f64::from(bout.facing(i)));
                                    if age == 6 {
                                        assert!(
                                            pitch > PI / 2.,
                                            "blade never loaded behind the head"
                                        );
                                    }
                                    assert!(
                                        pitch <= previous_pitch + 0.04,
                                        "cleave reversed at {tick}"
                                    );
                                    assert!(
                                        direction.x.abs() < 0.65,
                                        "cleave went sideways at {tick}"
                                    );
                                    // A descending tip can hide a half-roll. The
                                    // knuckles must lead along the cutting arc.
                                    let tangent = V::new(
                                        0.,
                                        -pitch.cos(),
                                        pitch.sin() * f64::from(bout.facing(i)),
                                    );
                                    let knuckles = arm.wrist * rigs[i].arms.knuckle.normalize();
                                    assert!(
                                        knuckles.dot(tangent) > 0.65,
                                        "cleave grip rolled at {tick}"
                                    );
                                    previous_pitch = pitch;
                                }
                            }
                            let opponent = 1 - i;
                            let sign = f64::from(bout.facing(i));
                            let limit =
                                armed::front_limit(&rigs[opponent], &poses[opponent], false, sign);
                            assert!(tips[i].z * sign <= limit + 0.06,
                                "{action:?} blade through opponent at tick {tick}, gap {} penetration {}", bout.gap(), tips[i].z * sign - limit);
                            for (center, radius) in armed::cores(&rigs[i], pose) {
                                let d = center - hilt;
                                let along = d.dot(direction).clamp(0.1, 0.913);
                                assert!(
                                    (d - direction * along).length() >= radius - 0.035,
                                    "{action:?} blade through self at tick {tick}, depth {}",
                                    radius - (d - direction * along).length()
                                );
                            }
                        }
                        if let Some(previous) = prior_tip {
                            for (a, b) in tips.into_iter().zip(previous) {
                                let delta = a.distance(b);
                                maxima[m] = maxima[m].max(delta);
                                if prior_stop && bout.hit_stop > 0 {
                                    assert!(
                                        delta < 1e-8,
                                        "{action:?} blade moved {delta} during hit stop"
                                    );
                                }
                            }
                        }
                        prior_tip = Some(tips);
                        prior_stop = bout.hit_stop > 0;
                        if bout.players[leader].action == action
                            && bout.players[leader].age == cue
                            && contacts == 0
                        {
                            contacts += 1;
                            let (attack, victim) = (&rigs[leader], &rigs[1 - leader]);
                            let sign = f64::from(bout.facing(leader));
                            let target = armed::target_point(
                                victim,
                                &poses[1 - leader],
                                bout.players[1 - leader].action == Action::Cover,
                                action,
                                sign,
                            );
                            let error = if action == Action::Bash {
                                let panel = shield::panel(attack, &poses[leader]);
                                assert!(
                                    panel.axis.y < -0.78 && panel.normal.z * sign > 0.90,
                                    "shield presented its edge at impact: {:?} {:?}",
                                    panel.axis,
                                    panel.normal
                                );
                                panel.center.distance(target)
                            } else {
                                let arm = attack.arm(&poses[leader], 0);
                                let (_, edge, hilt) = armed::blade(attack);
                                let start = arm.hand + arm.wrist * hilt;
                                // A tip on target is insufficient if the pommel has
                                // been pulled back against the attacker's chest.
                                let reach = arm.hand.distance(arm.socket);
                                let ahead = (start.z - arm.socket.z) * sign;
                                let line = arm.wrist * edge;
                                let pommel = start - line * 0.174;
                                let axis = attack.arms.fore[0].normalize();
                                let flex = axis
                                    .angle_between(poses[leader].frame.q[9] * axis)
                                    .to_degrees();
                                assert!(
                                    flex < 40.,
                                    "{action:?} overloaded the wrist at impact ({flex}°)"
                                );
                                if action == Action::Cleave {
                                    // Rolling palm-up at contact turns a descending
                                    // cut into a scoop even with a correct tip arc.
                                    assert!(line.y < 0.02, "cleave approached from below {line:?}");
                                    let knuckles = arm.wrist * attack.arms.knuckle.normalize();
                                    assert!(
                                        knuckles.y < -0.35,
                                        "cleave grip rolled over {knuckles:?}"
                                    );
                                }
                                // A raised shield intercepts the descending blade
                                // higher and closer than an undefended torso.
                                // A lateral cut extends across the body as well as forward.
                                let min_forward = if action == Action::Slash { 0.37 } else { 0.44 };
                                if action == Action::Slash && !block {
                                    assert!(line.y.abs() < 0.35, "slash must cross the torso");
                                }
                                assert!(reach > 0.45 && ahead > 0. && (block || ahead > min_forward),
                                    "{action:?} block={block} wrist reach={reach}, hilt ahead={ahead}");
                                assert!(pommel.distance(arm.socket) > 0.30);
                                let along = ((target - start).dot(line)).clamp(0.12, 0.913);
                                (start + line * along).distance(target)
                            };
                            assert!(error < 0.15,"{action:?} swap={swap} lead={leader} blocked={block} contact error={error}");
                        }
                    }
                    assert_eq!(contacts, 1, "{action:?} did not reach its contact cue");
                }
            }
        }
    }
    for (action, (measured, bound)) in ["slash", "cleave", "bash"]
        .into_iter()
        .zip(maxima.into_iter().zip([0.60, 0.51, 0.18]))
    {
        assert!(measured < bound, "{action} point moved {measured} per tick");
    }
}

#[test]
fn unarmed_fists_wrap_the_thumb_across_both_vesper_hands() {
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    for name in ["kael", "lyra"] {
        let digits = crate::rig_fixture::finger_digits(name);
        for side in 0..2 {
            let i = side * 5;
            let palm = digits[i + 2].offsets[0].normalize();
            let edge = digits[i + 1].offsets[0] - digits[i + 4].offsets[0];
            let edge = (edge - palm * edge.dot(palm)).normalize();
            let normal = palm.cross(edge) * if side == 0 { 1. } else { -1. };
            let points = digits[i..i + 5]
                .iter()
                .map(|digit| {
                    let rotations = digit.rotations(Hand::striking(), 0.);
                    let later = digit.rotations(Hand::striking(), 1.37);
                    assert!(rotations
                        .into_iter()
                        .zip(later)
                        .all(|(q, r)| q.angle_between(r) < 1e-6));
                    let mut at = V::ZERO;
                    let mut turn = Q::IDENTITY;
                    std::array::from_fn::<_, 4, _>(|j| {
                        at += turn * digit.offsets[j];
                        turn *= rotations[j];
                        V::new(at.dot(palm), at.dot(edge), at.dot(normal))
                    })
                })
                .collect::<Vec<_>>();
            for (digit, p) in points.iter().enumerate().skip(1) {
                assert!(
                    p[3].x < p[0].x - 0.018,
                    "{name} side={side} digit={digit} not tucked"
                );
                assert!(
                    (-0.038..-0.009).contains(&p[3].z),
                    "{name} side={side} digit={digit} tip {p:?}"
                );
            }
            let tip = points[0][3];
            let index = &points[1];
            let closest = |a: V, b: V| {
                let delta = b - a;
                (a + delta * ((tip - a).dot(delta) / delta.length_squared()).clamp(0., 1.))
                    .distance(tip)
            };
            let oppose = index
                .windows(2)
                .map(|p| closest(p[0], p[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                (0.008..0.016).contains(&oppose),
                "{name} side={side} thumb/index gap {oppose}"
            );
            assert!(
                tip.x < index[1].x && tip.y < index[1].y - 0.004,
                "{name} side={side} thumb did not fold across index"
            );
            let middle = points[2]
                .windows(2)
                .map(|p| closest(p[0], p[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                middle > 0.009,
                "{name} side={side} thumb intersected middle {middle}"
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::{rig_fixture::skin_pose::SkinPose, skin_quality::SkinQuality};
            let body = player(name);
            let rigs = [rig(name, &body), rig(name, &body)];
            let pose = Director::default().sample(&bank, &Bout::new(Mode::Versus), &rigs, 0.)[0];
            let skin = SkinQuality::load(name);
            let avatar = SkinPose::load(name);
            for weight in [0., 0.25, 0.5, 0.75, 1.] {
                let mut hand = Hand::new(0.);
                hand.blend(Hand::striking(), weight);
                let local = avatar.baked(&pose.frame, [hand; 2], 0.);
                let metrics = skin.evaluate(|joint| local.get(joint));
                assert_eq!(metrics.len(), 88);
                for joint in metrics {
                    assert!(
                        !joint.fails(),
                        "{name} fist weight {weight} {} {:?}",
                        joint.joint,
                        joint.failures().collect::<Vec<_>>()
                    );
                }
                skin.angles.check(
                    |joint| local.get(joint).unwrap(),
                    |joint, metric, value, limit| {
                        assert!(
                            value <= limit,
                            "{name} fist weight {weight} {joint} {metric} {value} > {limit}"
                        );
                    },
                );
            }
        }
    }
}

#[test]
fn whip_carries_the_wrist_and_releases_into_runout() {
    use game_sim::mobpit::sparring::WRESTLE;
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for lead in 0..2 {
            for backwards in [false, true] {
                let mut d = Director::default();
                let mut b = Bout::new(Mode::Versus);
                let mut seen = false;
                let mut exit_checked = false;
                let mut last = None::<[[spacing::Capsule; 15]; 2]>;
                let mut maximum = 0_f64;
                let mut grip_error = 0_f64;
                let mut radial_error = 0_f64;
                let mut support_height = 0_f64;
                let mut min_along = 1_f64;
                let mut release = None::<f64>;
                let mut receiver_end = 0.;
                let mut grip_frames = 0;
                for tick in 0..75 {
                    let mut keys = [WRESTLE; 2];
                    keys[lead] |= match tick {
                        0 => GRAB,
                        30 => GRAB | if backwards { DOWN } else { UP },
                        _ => 0,
                    };
                    d.step(&bank, &mut b, &rigs, keys);
                    let other = 1 - lead;
                    for step in 0..8 {
                        let alpha = f64::from(step) / 8.;
                        let poses = d.sample(&bank, &b, &rigs, alpha);
                        let hull = [0, 1].map(|i| {
                            let chains = spacing::inner(&rigs[i], &poses[i]);
                            std::array::from_fn(|k| chains[k / 3][k % 3])
                        });
                        if let Some(previous) = last {
                            for (now, past) in hull.iter().flatten().zip(previous.iter().flatten())
                            {
                                maximum = maximum
                                    .max(now.a.distance(past.a).max(now.b.distance(past.b)) * 240.);
                            }
                        }
                        last = Some(hull);
                        let Some(pair) = b.exchange.filter(|p| p.action == Action::Whip) else {
                            if seen && !exit_checked {
                                for (i, pose) in poses.iter().enumerate() {
                                    assert!(
                                        (pose.frame.hips.z - f64::from(b.players[i].x) / 1000.)
                                            .abs()
                                            < 0.08
                                    );
                                }
                                exit_checked = true;
                            }
                            continue;
                        };
                        seen = true;
                        let age = f64::from(pair.age) + alpha;
                        let sign = f64::from(pair.whip_direction);
                        for pose in &poses {
                            assert!(pose.frame.q.iter().all(|q| q.is_normalized()));
                            assert!(pose.soles.iter().all(|v| v.y >= -0.002));
                            if age >= 4. {
                                support_height =
                                    support_height.max(pose.soles[0].y.min(pose.soles[1].y));
                            }
                        }
                        if (8. ..=18.).contains(&age) {
                            let arm = rigs[other].arm(&poses[other], 0);
                            let grip = arm_points(&rigs[lead], &poses[lead], 1)[2];
                            let target = arm.elbow.lerp(arm.hand, 0.84);
                            grip_error = grip_error.max(grip.distance(target));
                            let axis = arm.hand - arm.elbow;
                            let along = ((grip - arm.elbow).dot(axis) / axis.length_squared())
                                .clamp(0., 1.);
                            radial_error =
                                radial_error.max(grip.distance(arm.elbow.lerp(arm.hand, along)));
                            min_along = min_along.min(along);
                            grip_frames += usize::from(poses[lead].hands[1].wrap > 0.75);
                        }
                        if pair.age == 22 && step == 0 {
                            release = Some(poses[other].frame.hips.z * sign);
                            assert!(poses[lead].hands[1].wrap < 0.15, "wrist did not release");
                            assert!((poses[other].frame.q[0] * V::Z).z * sign > 0.5);
                        }
                        if age > 35. {
                            receiver_end = poses[other].frame.hips.z * sign;
                        }
                    }
                }
                assert!(seen, "second grab never entered Whip");
                assert!(b.exchange.is_none());
                assert!(exit_checked);
                assert!(maximum < 19., "whip pivot speed {maximum:.3} m/s");
                assert!(
                    support_height < 0.012,
                    "whip support foot lifted {support_height:.3}m"
                );
                assert!(
                    grip_frames >= 75,
                    "wrist was held for only {grip_frames} samples"
                );
                assert!(min_along > 0.40, "grip slid off the lower arm");
                assert!(
                    radial_error < 0.11 && grip_error < 0.135,
                    "grip separation {radial_error:.3}m, wrist target {grip_error:.3}m"
                );
                let travel = receiver_end - release.unwrap();
                assert!(travel > 0.95 && travel < 1.10, "runout {travel:.3}m");
            }
        }
    }
}

#[test]
fn confirmed_arena_knockout_freezes_contact_then_stays_on_the_ground() {
    use game_sim::mobpit::sparring::{ResultKind, INPUT_MASK, WRESTLE};
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for (armed, paired) in [
            (false, None),
            (true, None),
            (false, Some(Action::Slam)),
            (false, Some(Action::Knee)),
            (false, Some(Action::Shoulder)),
            (false, Some(Action::Hip)),
            (false, Some(Action::Reap)),
            (false, Some(Action::Double)),
            (false, Some(Action::Ground)),
        ] {
            let mut d = Director::default();
            let mut b = if armed {
                Bout::armed(Mode::Arena)
            } else {
                Bout::new(Mode::Arena)
            };
            b.delay_partner(300);
            if paired.is_none() {
                let half = if armed { 650 } else { 440 };
                b.players[0].x = -half;
                b.players[1].x = half;
            }
            let mut contact = None::<Pose>;
            let mut tail = 0;
            let mut quiet = 0;
            let mut last = None::<[[spacing::Capsule; 15]; 2]>;
            let mut speed = 0_f64;
            let mut lowest_head = f64::INFINITY;
            let mut down_head = None;
            let mut down_root = None::<V>;
            for tick in 0..140 {
                let input = if contact.is_some() {
                    (INPUT_MASK + 1) | if armed { 0 } else { WRESTLE }
                } else if armed {
                    if tick == 0 {
                        LIGHT
                    } else {
                        0
                    }
                } else if let Some(action) = paired {
                    WRESTLE
                        | match (tick, action) {
                            (0, Action::Double | Action::Ground) => DOWN | GRAB,
                            (0, _) => GRAB,
                            (30, Action::Slam) => UP | HEAVY,
                            (30, Action::Shoulder) => HEAVY,
                            (30, Action::Hip) => UP | LIGHT,
                            (30, Action::Reap) => DOWN | HEAVY,
                            (30, Action::Knee) | (63, Action::Ground) => LIGHT,
                            _ => 0,
                        }
                } else {
                    WRESTLE | if tick == 0 { HEAVY } else { 0 }
                };
                d.step(&bank, &mut b, &rigs, [input, 0]);
                if contact.is_none()
                    && b.feedback.who == 0
                    && matches!(b.feedback.kind, ResultKind::Landed | ResultKind::Blocked)
                    && b.feedback.points > 0
                    && !(paired == Some(Action::Ground) && b.feedback.action == Action::Double)
                {
                    tail = b.knockout_ticks() - u16::from(b.hit_stop);
                    if let Some(action) = paired {
                        assert_eq!(b.feedback.action, action);
                    }
                    contact = Some(d.sample(&bank, &b, &rigs, 0.)[1]);
                    d.confirm_knockout(Some(b.feedback.tick));
                }
                if contact.is_some() && b.hit_stop == 0 {
                    quiet += 1;
                }
                for frame in 0..8 {
                    let alpha = f64::from(frame) / 8.;
                    let poses = d.sample(&bank, &b, &rigs, alpha);
                    for pose in &poses {
                        assert!(pose.frame.q.iter().all(|q| q.is_normalized()));
                        assert!(pose.soles.iter().all(|p| p.y >= -0.002));
                    }
                    let hull = [0, 1].map(|i| {
                        let chains = spacing::inner(&rigs[i], &poses[i]);
                        std::array::from_fn(|k| chains[k / 3][k % 3])
                    });
                    if let Some(previous) = last {
                        for (now, past) in hull.iter().flatten().zip(previous.iter().flatten()) {
                            speed = speed
                                .max(now.a.distance(past.a).max(now.b.distance(past.b)) * 240.);
                        }
                    }
                    last = Some(hull);
                    if let Some(frozen) = contact.filter(|_| quiet == 0 && b.hit_stop > 0) {
                        assert_eq!(poses[1].frame.hips, frozen.frame.hips);
                        assert_eq!(poses[1].frame.q, frozen.frame.q);
                    }
                    if quiet > 0 {
                        lowest_head = lowest_head.min(rigs[1].head_point(&poses[1]).y);
                    }
                    if poses[1].knocked_out && armed {
                        let a = rigs[1].arm(&poses[1], 0);
                        let (_, edge, hilt) = armed::blade(&rigs[1]);
                        let hilt = a.hand + a.wrist * hilt;
                        let edge = a.wrist * edge;
                        // Don't roll out to the wrist limit and back to level the sword.
                        let roll = crate::anatomy::roll(
                            poses[1].frame.q[9],
                            rigs[1].arms.fore[0].normalize(),
                        );
                        assert!(roll.abs() < 1.2, "grip roll {roll} at {quiet}");
                        let panel = shield::panel(&rigs[1], &poses[1]);
                        assert!((hilt + edge * armed::BLADE_LENGTH).y >= -0.008);
                        assert!((hilt - edge * 0.174).y >= -0.008);
                        assert!(panel.center.y - panel.support(-V::Y) >= -0.008);
                    }
                    if tail > 0 && quiet >= tail {
                        // Drop a raised guard and unwrap the legs before the
                        // room hands the body off to the world renderer.
                        let wrist = [0, 1].map(|i| rigs[1].arm(&poses[1], i).hand.y);
                        let shoe = poses[1].soles.map(|s| s.y);
                        assert!(
                            wrist.iter().all(|y| *y < 0.10),
                            "{paired:?} wrists {wrist:?}"
                        );
                        assert!(
                            shoe.iter().all(|y| *y < 0.055) && shoe.iter().any(|y| *y < 0.01),
                            "{paired:?} soles {shoe:?}"
                        );
                        let head = rigs[1].head_point(&poses[1]).y;
                        if let Some(root) = down_root {
                            assert!(
                                poses[1].frame.hips.distance(root) < 0.06,
                                "settled corpse moved"
                            );
                        } else {
                            down_root = Some(poses[1].frame.hips);
                        }
                        down_head = Some(head);
                        if paired.is_some_and(Action::ends_grounded) {
                            assert!(head < 0.24, "{paired:?} head {head}");
                            assert!(b.exchange.is_none());
                        }
                        // No standing fall or get-up after a paired landing.
                        assert!(
                            head < 0.65,
                            "KO still upright: armed={armed}, paired={paired:?}, head={head:.3}"
                        );
                        assert!(poses[1].frame.hips.y + rigs[1].rest.y < 0.55);
                        assert!(poses[1].sweep.is_none());
                        assert!(poses[1].knocked_out);
                        assert!((poses[1].frame.q[0] * V::Y).y < 0.75);
                    }
                }
                if tail > 0 && quiet >= tail + 2 {
                    break;
                }
            }
            assert!(contact.is_some(), "expected confirmed contact");
            assert!(down_head.is_some(), "KO visual tail did not finish");
            assert!(speed < 19., "KO pivot speed {speed:.2} m/s");
            assert!(lowest_head < 0.35);
        }
    }
}

#[test]
fn spar_knockout_finishes_standing_hits_and_throws_on_either_side_even_for_late_viewers() {
    use game_sim::mobpit::sparring::WRESTLE;
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    let rigs = [rig("kael", &k), rig("lyra", &l)];
    for down in [0, 1] {
        let up = 1 - down;
        for action in [Action::Slam, Action::Uppercut, Action::Cleave] {
            // Put either actor into the same attack before the decisive
            // frame, without relying on the CPU's choice of opener.
            let armed = action == Action::Cleave;
            let mut bout = if armed {
                Bout::armed(Mode::Versus)
            } else {
                Bout::new(Mode::Versus)
            };
            let mut director = Director::default();
            bout.players[down].health = 1;
            let mut history = Vec::new();
            for tick in 0..155 {
                let mut keys = [if armed { 0 } else { WRESTLE }; 2];
                keys[up] |= match (tick, action) {
                    (0, Action::Slam) => GRAB,
                    (3, Action::Slam) => UP | HEAVY,
                    (0, _) => HEAVY,
                    _ => 0,
                };
                if bout.players[up].action == action {
                    bout.mode = Mode::Spar;
                    bout.delay_partner(100);
                }
                history.push((bout.clone(), keys));
                director.step(&bank, &mut bout, &rigs, keys);
                if bout.winner.is_some() {
                    break;
                }
            }
            assert_eq!(bout.winner, Some(up), "{action:?}, down {down}");
            let check = |poses: [Pose; 2]| {
                let head = rigs[down].head_point(&poses[down]);
                assert!(poses[down].soles.iter().all(|p| p.y.abs() < 0.005));
                for side in 0..2 {
                    assert!(rigs[down].arm(&poses[down], side).hand.y < 0.10);
                }
                if armed {
                    let arm = rigs[down].arm(&poses[down], 0);
                    let (_, edge, hilt) = armed::blade(&rigs[down]);
                    let tip = arm.hand + arm.wrist * (hilt + edge * armed::BLADE_LENGTH);
                    assert!((0.0..0.035).contains(&tip.y), "blade tip {tip:?}");
                }
                assert!(poses[down].knocked_out && !poses[up].knocked_out);
                assert!(head.y < 0.45, "{action:?}, down {down}, head {head:?}");
                assert!(rigs[up].head_point(&poses[up]).y > 1.25);
                head
            };
            let live = check(director.sample(&bank, &bout, &rigs, 0.));
            let last = &history[history.len() - 10..];
            let mut late = Director::default();
            let mut replay = last[0].0.clone();
            for &(_, keys) in last {
                late.step(&bank, &mut replay, &rigs, keys);
            }
            let recovered = check(late.sample(&bank, &replay, &rigs, 0.));
            assert!(
                live.distance(recovered) < 0.25,
                "{action:?}, down {down}, live {live:?}, late {recovered:?}"
            );
        }
    }
}

#[test]
fn late_arena_knockout_checkpoint_keeps_the_landed_victim_down() {
    use game_sim::mobpit::sparring::{ResultKind, INPUT_MASK, WRESTLE};
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    let rigs = [rig("kael", &k), rig("lyra", &l)];
    for slam in [false, true] {
        let mut bout = Bout::new(Mode::Arena);
        bout.delay_partner(300);
        if !slam {
            bout.players[0].x = -440;
            bout.players[1].x = 440;
        }
        let mut lethal = None;
        let mut tail = 0;
        // A late view has the accepted Bout checkpoint, but no pose
        // trajectory from the original impact or paired landing.
        for tick in 0..140 {
            let keys = WRESTLE
                | if lethal.is_some() {
                    INPUT_MASK + 1
                } else if slam {
                    match tick {
                        0 => GRAB,
                        30 => UP | HEAVY,
                        _ => 0,
                    }
                } else if tick == 0 {
                    HEAVY
                } else {
                    0
                };
            bout.step([keys, 0]);
            if lethal.is_none()
                && bout.feedback.kind == ResultKind::Landed
                && bout.feedback.who == 0
                && bout.feedback.points > 0
            {
                lethal = Some(bout.feedback.tick);
            }
            if lethal.is_some() && bout.hit_stop == 0 {
                tail += 1;
            }
            if tail >= 23 && bout.exchange.is_none() {
                break;
            }
        }
        let mut director = Director::default();
        director.confirm_knockout(lethal);
        director.step(&bank, &mut bout, &rigs, [WRESTLE | (INPUT_MASK + 1), 0]);
        let poses = director.sample(&bank, &bout, &rigs, 0.);
        assert!(lethal.is_some());
        assert!(poses[1].knocked_out);
        assert!(rigs[1].head_point(&poses[1]).y < 0.65);
        assert!(poses[1].frame.hips.y + rigs[1].rest.y < 0.55);
    }
}

#[test]
fn wardrobe_extremes_keep_gripping_hands_and_supports_on_their_marks() {
    use crate::wardrobe::Outfit;
    use game_sim::vesper::{Kit, BUILD, HEIGHT};
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let a = player("kael");
    let b = player("lyra");
    let rigs = [rig("kael", &a), rig("lyra", &b)];
    let scale = |setting| {
        V::from_array(
            Outfit {
                look: HEIGHT.set(BUILD.set(0, setting), setting),
                physique: 0,
                kit: Kit(0),
                stowed: false,
                fine: false,
                close: true,
            }
            .scale(),
        )
    };
    for scales in [[scale(7), scale(0)], [scale(0), scale(7)]] {
        let mut d = Director::default();
        let mut bout = Bout::new(Mode::Practice);
        d.set_outfits(scales);
        let mut grip_error = 0.;
        let mut sole_error = 0.;
        let mut grips = 0;
        let mut plants = 0;
        let mut previous: Option<[Pose; 2]> = None;
        for tick in 0..150 {
            let key = match tick {
                8 => GRAB,
                42 => UP | HEAVY,
                _ => 0,
            };
            d.step(&bank, &mut bout, &rigs, [key, 0]);
            for step in 0..8 {
                let alpha = f64::from(step) / 8.;
                let raw = d.original(&bank, &bout, &rigs, alpha);
                let posed = d.sample(&bank, &bout, &rigs, alpha);
                if let Some(last) = previous {
                    for i in 0..2 {
                        for (k, q) in posed[i].frame.q.iter().enumerate() {
                            let turn = last[i].frame.q[k].angle_between(*q);
                            assert!(
                                turn < 0.225,
                                "tick {tick}.{step}, actor {i} joint {k} rotated {turn}"
                            );
                        }
                    }
                }
                previous = Some(posed);
                let world = |j: usize, p: &Pose, pt: V| {
                    let pivot = (rigs[j].rest + p.frame.hips).with_y(0.);
                    pivot + scales[j] * (pt - pivot)
                };
                for i in 0..2 {
                    let other = 1 - i;
                    let rig = &rigs[i];
                    let parts = spacing::inner(&rigs[other], &raw[other]);
                    for side in 0..2 {
                        let grip = arm_points(rig, &raw[i], side)[2];
                        let on_skin = parts
                            .iter()
                            .flatten()
                            .any(|c| c.closest(grip).distance(grip) < c.radius + 0.06);
                        if on_skin {
                            grips += 1;
                            let mark = world(other, &raw[other], grip);
                            grip_error += world(i, &posed[i], arm_points(rig, &posed[i], side)[2])
                                .distance(mark);
                        }
                        let foot = raw[i].soles[side];
                        if foot.y < 0.015 {
                            plants += 1;
                            sole_error += world(i, &posed[i], posed[i].soles[side]).distance(foot);
                        }
                        assert!(posed[i].soles[side].y >= -1e-6);
                    }
                }
            }
        }
        // Mean displacement of the original contact marks in metres.
        assert!(grips > 500 && plants > 900);
        assert!(
            grip_error / f64::from(grips) < 0.03,
            "{grip_error} for {grips} grips"
        );
        assert!(
            sole_error / f64::from(plants) < 0.018,
            "{sole_error} for {plants} plants"
        );
    }
}

#[test]
fn a_mount_carries_weight_from_shoes_to_knees_in_both_directions() {
    use game_sim::mobpit::sparring::WRESTLE;
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let a = player("kael");
    let b = player("lyra");
    let rigs = [rig("kael", &a), rig("lyra", &b)];
    for (lead, street) in [(0, false), (1, false), (0, true)] {
        for direction in [UP, DOWN] {
            let mut d = Director::default();
            let mut bout = if street {
                Bout::street(930, None, Default::default(), None)
            } else {
                Bout::new(Mode::Versus)
            };
            let mut count = 0;
            for tick in 0..148 {
                let mut keys = [WRESTLE; 2];
                keys[lead] |= match tick {
                    0 => GRAB,
                    3 => direction | HEAVY,
                    _ if street && bout.mount_choice() == Some(false) => GRAB,
                    62 if !street && direction == DOWN => GRAB,
                    85 if !street && direction == UP => GRAB,
                    _ => 0,
                };
                d.step(&bank, &mut bout, &rigs, keys);
                let Some(pair) = bout.exchange else { continue };
                if pair.action != Action::Mount {
                    continue;
                }
                let attacker = &rigs[lead];
                let defender = &rigs[1 - lead];
                for step in 0..8 {
                    let actors = d.sample(&bank, &bout, &rigs, f64::from(step) / 8.);
                    let p = &actors[lead];
                    let q = &p.frame.q;
                    let mut support = f64::INFINITY;
                    for (i, leg) in attacker.legs.iter().enumerate() {
                        let knee = attacker.rest
                            + p.frame.hips
                            + q[0] * (leg.socket + q[14 + i * 4] * leg.thigh);
                        support = support.min(p.soles[i].y).min(knee.y - 0.066);
                    }
                    let second = &actors[1 - lead];
                    let pelvis = (defender.rest + second.frame.hips).y;
                    assert!(support.abs() <= 0.001, "air gap {support} at {}", pair.age);
                    assert!(
                        pelvis < 0.14,
                        "hip height {pelvis}, {direction} lead {lead} at {}",
                        pair.age
                    );
                    // A spectator can join during the transition itself.
                    if step == 0 && (pair.age == 7 || pair.age == 16) {
                        let resumed = Director::default().sample(&bank, &bout, &rigs, 0.);
                        for i in 0..2 {
                            let diff = actors[i].frame.hips.distance(resumed[i].frame.hips);
                            assert!(
                                diff < 0.10,
                                "cold mount {i} at {} differs by {diff}",
                                pair.age
                            );
                        }
                    }
                    count += 1;
                }
            }
            assert_eq!(count, Action::Mount.duration() * 8);
        }
    }
}

#[test]
fn pushing_off_a_takedown_keeps_support_and_continues_the_receivers_get_up() {
    use game_sim::mobpit::{
        fight::released_knockdown,
        sparring::{MODIFIER, WRESTLE},
    };
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for (choice, ground_punch, expected) in [
            (MODIFIER | LIGHT, false, Action::Double),
            (MODIFIER | LIGHT, true, Action::Ground),
            (UP | HEAVY, false, Action::Mount),
            (UP | HEAVY, true, Action::Ground),
            (DOWN | HEAVY, false, Action::Mount),
            (DOWN | HEAVY, true, Action::Ground),
        ] {
            let mut director = Director::default();
            let mut b = Bout::street(940, None, Default::default(), None);
            for tick in 0..180 {
                let press = match (tick, b.players[0].action) {
                    (0, _) => GRAB,
                    (3, _) => choice,
                    _ if b.mount_choice() == Some(false) => GRAB,
                    (_, Action::Control) if ground_punch => LIGHT,
                    (_, Action::Control | Action::Ground) => DOWN,
                    (_, Action::Double) if !ground_punch => DOWN,
                    _ => 0,
                };
                director.step(&bank, &mut b, &rigs, [WRESTLE | press, 0]);
                if b.players[0].action != Action::Rise {
                    continue;
                }
                let entry = director.entry[0].as_ref().unwrap();
                // Track a material point, so a rolling sole cannot fake
                // a good plant by changing which corner is touching.
                let side = usize::from(entry.soles[1].y < 0.01);
                let (lead, at) = (&rigs[0], entry.soles[side]);
                assert!(at.y < 0.012);
                let (_, start, shoe) = lead.shoe_pose(entry, side);
                let mark = shoe.inverse() * (at - start);
                for j in 0..8 {
                    let p = &director.sample(&bank, &b, &rigs, f64::from(j) / 8.)[0];
                    let (_, ankle, turn) = lead.shoe_pose(p, side);
                    let drift = (ankle + turn * mark - at).with_y(0.).length();
                    assert!(drift < 0.012, "post slid {drift} m at {}", b.players[0].age);
                    assert!(p.soles[0].y.min(p.soles[1].y) < 0.012);
                    if b.street_can_move() {
                        assert!(p.soles[1 - side].y < 0.012, "other foot still in the air");
                        break;
                    }
                }
                if b.street_can_move() {
                    break;
                }
            }
            assert_eq!(b.feedback.action, expected);
            assert_eq!(b.players[1].action, Action::Rise);
            assert!(b.street_can_move());
            let rig = &rigs[1];
            let last = director.sample(&bank, &b, &rigs, 0.);
            let head = rig.head_point(&last[1]).y;
            let age = f64::from(released_knockdown(&b.players[1], false));
            let next = rig.head_point(&clothesline::recovery(&bank, rig, age)).y;
            assert!(
                (next - head).abs() < 0.035,
                "swap={swap} punch={ground_punch}: {head} -> {next}"
            );
        }
    }
}

#[test]
fn street_landings_reserve_space_for_the_whole_body_on_both_casts() {
    use game_sim::mobpit::{
        fight::throw_space,
        sparring::{MODIFIER, WRESTLE},
    };
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let k = player("kael");
    let l = player("lyra");
    for swap in [false, true] {
        let mut rigs = [rig("kael", &k), rig("lyra", &l)];
        if swap {
            rigs.swap(0, 1);
        }
        for (keys, action) in [
            (HEAVY, Action::Shoulder),
            (LIGHT | UP, Action::Hip),
            (HEAVY | UP, Action::Slam),
            (HEAVY | DOWN, Action::Reap),
            (LIGHT | MODIFIER, Action::Double),
        ] {
            let mut director = Director::default();
            let mut bout = Bout::street(940, None, Default::default(), None);
            let mut frames = 0;
            for t in 0..140 {
                let press = match t {
                    0 => GRAB,
                    30 => keys,
                    _ => 0,
                };
                director.step(&bank, &mut bout, &rigs, [WRESTLE | press, 0]);
                let Some(pair) = bout.exchange.filter(|e| e.action == action) else {
                    if frames != 0 {
                        break;
                    }
                    continue;
                };
                let center = V::Z * (f64::from(pair.center) * 0.001);
                let local = |[x, z]: [f32; 2]| center + V::new(f64::from(x), 0., f64::from(z));
                let poses = director.sample(&bank, &bout, &rigs, 0.);
                for i in 0..2 {
                    for limb in spacing::inner(&rigs[i], &poses[i]).into_iter().flatten() {
                        for point in [limb.a, limb.point(0.5), limb.b] {
                            let p = point.with_y(0.);
                            assert!(throw_space(action).iter().any(|s| {
                                let line = spacing::Capsule { a:local(s.a), b:local(s.b), radius:f64::from(s.radius) };
                                line.closest(p).distance(p) + limb.radius <= line.radius
                            }), "{action:?} age {} actor {i} reaches {p:?} beyond the street clearance", pair.age);
                        }
                    }
                }
                frames += 1;
            }
            assert!(frames > 20, "missing {action:?} samples");
        }
    }
}
