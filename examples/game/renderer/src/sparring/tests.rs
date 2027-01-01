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
