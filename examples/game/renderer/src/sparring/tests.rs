use super::*;
use crate::rig_fixture::{hand, player};
use game_sim::mobpit::sparring::{Mode, DOWN, GRAB, GUARD, HEAVY, LIGHT, UP};

fn rig<'a>(name: &str, bones: &'a (Rig, V, [Leg; 2])) -> Body<'a> {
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
                    let knuckle = arm_points(&rigs[0], &poses[0], side)[2];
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
                .angle_between(fist)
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
            for hand in standing(&bank, &fighter, 1., t, 0.).hands {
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
    for (digit, weight) in [
        ("index", 0.2),
        ("middle", 0.2),
        ("ring", 0.),
        ("pinky", 0.),
        ("thumb", 0.),
    ] {
        let actual = grip.finger(&format!("right_hand_{digit}_2"), Q::IDENTITY, hilt, fist);
        assert!(actual.angle_between(hilt.slerp(fist, weight)) < 1e-6);
        let strap = grip.finger(&format!("left_hand_{digit}_2"), Q::IDENTITY, hilt, fist);
        assert!(strap.angle_between(hilt.slerp(fist, 0.8)) < 1e-6);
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
                                let wrist = pose.frame.q[9].angle_between(Q::IDENTITY).to_degrees();
                                assert!(
                                    wrist < 75.,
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
                                armed::shield(attack, &poses[leader]).distance(target)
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
                                if action == Action::Cleave {
                                    // Rolling palm-up at contact turns a descending
                                    // cut into a scoop even with a correct tip arc.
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
