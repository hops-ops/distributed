//! The runner keeps moving past the resident while extending the inside
//! arm across the upper chest or back. After release the fall continues on the
//! pedestrian alone with the same pose and local origin.
mod fit;
use super::{guard, knockout, smooth, Bank, Body, Hand, Pose, Take, PI, Q, V};
use crate::motion_bank::Clip;
pub(crate) use fit::Chest;
pub(super) use fit::Sweep;
use game_sim::mobpit::{
    fight::{FALL_STAND_START, KNOCKDOWN_TICKS},
    sparring::Clothesline,
};

pub(crate) fn recovery(bank: &Bank, rig: &Body<'_>, age: f64) -> Pose {
    let idle = Clip::Idle.sample(0.23);
    let mut pose = Pose::new(idle, 0.18);
    // Finish a short braking step. Keep the stance staggered as the
    // shoulders take the impact, before the hips start to roll back.
    let step = Clip::BackWalk.sample(0.18 + 0.24 * smooth((age + 10.) / 10.));
    for i in 14..22 {
        pose.frame.q[i] = idle.q[i].slerp(step.q[i], 0.54);
    }
    // Cut directly to the breakfall, skipping the pull and the reaping
    // leg in the original paired throw. The landing has its own root.
    let phase = 0.30 + (age / 17.).clamp(0., 1.) * 0.29 + 0.41 * smooth((age - 17.) / 9.);
    let mut fall = Pose::new(bank.sample(Take::Reap, true, phase), 0.14);
    fall.turn(PI);
    fall.frame.hips.x *= 0.35;
    fall.frame.hips.z = 0.;
    pose.mix(&fall, smooth(age / 7.));
    if age > 0. {
        let mut stand = Pose::new(
            bank.sample(
                Take::Stand,
                false,
                ((age - f64::from(FALL_STAND_START))
                    / f64::from(KNOCKDOWN_TICKS - FALL_STAND_START))
                .clamp(0., 1.),
            ),
            0.18,
        );
        stand.frame.hips.z *= 0.25;
        // Spread the arms to meet the road instead of reaching back
        // for the throwing partner as the original grip opens.
        for i in 6..14 {
            pose.frame.q[i] = idle.q[i].slerp(stand.frame.q[i], smooth((age - 3.) / 10.));
        }
        pose.mix(&stand, smooth((age - 16.) / 7.));
        pose.mix(
            &guard(bank, 0.),
            smooth((age - 43.) / (f64::from(KNOCKDOWN_TICKS) - 43.)),
        );
    }
    // The chest yields first. Carry the shoulders back and throw the
    // arms out for balance, then tuck the chin into the breakfall.
    let anticipate = smooth((age + 8.) / 7.);
    // Contact freezes both clocks for three ticks. Reach a readable
    // recoil on that very frame, with the chin lagging the shoulders.
    let recoil = smooth((age + 2.25) / 3.75);
    let free = smooth((12. - age) / 8.);
    let bend = (0.075 * anticipate - 0.405 * recoil) * free;
    let hips = pose.frame.q[0];
    pose.frame.q[1] = hips.inverse() * Q::from_rotation_x(bend) * hips * pose.frame.q[1];
    pose.frame.q[4] *=
        Q::from_rotation_x((0.075 * anticipate - 0.30 * smooth((age + 1.6) / 3.6)) * free);
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let arm = rig.arm(&pose, i);
        // Keep the near elbow tucked until the runner's arm clears.
        let open = smooth((age - 5.) / 3.);
        let weight = (0.055 * anticipate + 0.78 * open) * free;
        let back = Q::from_rotation_x(0.39 * weight);
        let out = Q::from_rotation_z(side * weight);
        pose.frame.q[7 + i * 4] = arm.parent.inverse() * back * out * arm.arm;
    }
    pose.strain = (0.23 * anticipate + 0.69 * recoil) * smooth((43. - age) / 18.);
    pose.frame.hips.y *= rig.scale();
    crate::anatomy::constrain(&mut pose.frame, rig.arms, rig.legs);
    rig.brace(&mut pose);
    let free = pose.frame.hips.y;
    knockout::ground(rig, &mut pose, true);
    let air = smooth((age - 2.) / 3.) * smooth((17. - age) / 4.);
    let lift = air * (free - pose.frame.hips.y).max(0.);
    pose.frame.hips.y += lift;
    for sole in &mut pose.soles {
        sole.y += lift;
    }
    pose
}

/// The walker is overtaken from behind and catches the fall on both hands.
/// Match the solo stumble at release, including its pelvis height and fingers.
fn rear_recovery(bank: &Bank, rig: &Body<'_>, age: f64) -> Pose {
    if age >= 7. {
        return super::stumble::sample(bank, rig, age);
    }
    let mut pose = Pose::new(Clip::Idle.sample(0.23), 0.18);
    let step = Pose::new(
        Clip::Walk.sample(0.26 + 0.24 * smooth((age + 9.) / 9.)),
        0.23,
    );
    pose.mix(&step, 0.55);
    pose.frame.hips.x = 0.;
    pose.frame.hips.z = 0.;
    pose.frame.hips.y *= rig.scale();
    let recoil = smooth((age + 2.25) / 3.75);
    let hips = pose.frame.q[0];
    pose.frame.q[1] = hips.inverse() * Q::from_rotation_x(0.37 * recoil) * hips * pose.frame.q[1];
    pose.frame.q[4] *= Q::from_rotation_x(0.24 * smooth((age + 1.6) / 3.6));
    pose.strain = 0.84 * recoil;
    pose.mix(
        &super::stumble::sample(bank, rig, age.max(0.)),
        smooth(age / 7.),
    );
    crate::anatomy::constrain(&mut pose.frame, rig.arms, rig.legs);
    rig.brace(&mut pose);
    knockout::ground(rig, &mut pose, true);
    pose
}

// The approaching runner is visible from the front. Start to raise
// the hands, then let the far arm fly out for balance. Keep the near
// elbow low as the runner passes. Both feed into the solo breakfall.
fn flinch(rig: &Body<'_>, pose: &mut Pose, near: usize, age: f64) {
    let brace = smooth((age + 7.) / 6.) * smooth((7. - age) / 5.);
    if brace <= 0. {
        return;
    }
    let hit = smooth((age + 2.) / 4.) * smooth((7. - age) / 4.);
    for (i, side) in [1., -1.].into_iter().enumerate() {
        let arm = rig.arm(pose, i);
        let (lift, spread, bend) = if i == near {
            let tuck = brace * smooth((4. - age) / 3.);
            (0.06 * tuck, 0.04 * tuck, 0.76 * tuck)
        } else {
            (0.20 * brace, 0.19 * brace + 0.58 * hit, 0.94 * brace)
        };
        let up = Q::from_rotation_z(side * spread) * Q::from_rotation_x(lift);
        let q = &mut pose.frame.q[7 + i * 4..];
        q[0] = arm.parent.inverse() * up * arm.arm;
        q[1] = arm.arm.inverse() * Q::from_rotation_x(bend) * arm.fore;
        crate::anatomy::Limb::arm(rig.arms.upper[i], rig.arms.fore[i]).constrain(q);
    }
}

pub(crate) fn sample(bank: &Bank, rigs: &[Body<'_>; 2], run: Clothesline, t: f64) -> [Pose; 2] {
    let hit = f64::from(Clothesline::CONTACT);
    let side = run.side();
    let hand = usize::from(side < 0.);
    let [a, b] = run.positions(t).map(|[x, z]| V::new(x, 0., z));
    let mut receiver = if run.from_behind() {
        rear_recovery(bank, &rigs[1], t - hit)
    } else {
        let mut pose = recovery(bank, &rigs[1], t - hit);
        pose.turn(PI);
        flinch(&rigs[1], &mut pose, hand, t - hit);
        pose
    };
    receiver.frame.hips += b;

    let rig = &rigs[0];
    // The same foot is forward at the hit, whether the run started
    // from the near edge of reach or one stride further back.
    let phase = 0.51 + (a.z + 0.185 + (a.x.abs() - 0.61) * 0.4) / (2.94 * rig.scale());
    let mut p = Pose::new(Clip::Run.sample(phase + 0.25 * side), 0.53);
    p.frame.hips.y *= rig.scale();
    p.frame.hips += a;
    let extend = smooth((t - 1.) / 7.) * smooth((16. - t) / 3.9);
    let turn = side * (0.31 - 0.68 * smooth((t - 4.) / 8.)) * extend;
    let hips = p.frame.q[0];
    p.frame.q[1] = hips.inverse() * Q::from_rotation_y(turn) * hips * p.frame.q[1];
    crate::anatomy::constrain(&mut p.frame, rig.arms, rig.legs);
    knockout::ground(rig, &mut p, true);
    let mut strike = p;
    let base = 6 + hand * 4;
    let source = Clip::Run.sample(0.25 * side);
    strike.frame.q[base..base + 4].copy_from_slice(&source.q[base..base + 4]);
    let arm = rig.arm(&strike, hand);
    let chest = rigs[1].torso(&receiver).0;
    let goal = V::new(
        arm.socket.x - side * 0.64 * rig.scale(),
        chest.y + 0.15,
        chest.z - 0.14 + 0.058 * smooth((t - hit + 2.) / 2.) - (b.z - a.z - 0.185),
    );
    rig.reach(&mut strike, hand, goal, 1., true);
    // Follow through about the shoulder while the runner passes,
    // keeping a neutral wrist and the inside of the elbow facing ahead.
    let parent = arm.parent;
    let swing = Q::from_rotation_y(-side * 1.32 * smooth((t - hit + 0.4) / 4.5));
    strike.frame.q[base + 1] = parent.inverse() * swing * parent * strike.frame.q[base + 1];
    strike.hands[hand] = Hand::striking();
    crate::anatomy::constrain(&mut strike.frame, rig.arms, rig.legs);
    p.mix(&strike, extend);
    crate::anatomy::constrain(&mut p.frame, rig.arms, rig.legs);
    p.strain = extend * 0.81;
    [p, receiver]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rig_fixture::player,
        sparring::{spacing, tests::rig},
    };

    pub(super) fn continuous(pose: &Pose, prev: &Pose, t: f64) {
        for (i, (q, r)) in pose.frame.q.into_iter().zip(prev.frame.q).enumerate() {
            // No single local joint may jump over seven degrees per
            // 240 Hz sample, even when running through on the other arm.
            let dot = q.dot(r).abs();
            assert!(
                dot > 3.5_f64.to_radians().cos(),
                "joint {i} snapped at {t} ({dot})"
            );
        }
    }

    fn check_pass(r: &[Body<'_>; 2], bank: &Bank, pass: Clothesline) {
        let mut prev = sample(bank, r, pass, 0.);
        let before = sample(bank, r, pass, f64::from(Clothesline::CONTACT) - 2.5);
        let impact = sample(bank, r, pass, f64::from(Clothesline::CONTACT));
        let head = |poses: &[Pose; 2]| r[1].head_point(&poses[1]);
        assert!(
            head(&impact).z - head(&before).z > 0.07,
            "{pass:?}: no recoil at hit-stop ({} m)",
            head(&impact).z - head(&before).z
        );
        for tick in 1..=Clothesline::RELEASE * 8 {
            let t = f64::from(tick) / 8.;
            let pair = sample(bank, r, pass, t);
            for i in 0..2 {
                continuous(&pair[i], &prev[i], t);
            }
            if pass.from_behind() {
                assert!(
                    (pair[1].frame.q[0] * V::Z).with_y(0.).normalize_or(V::Z).z > 0.8,
                    "receiver turned at {t}"
                );
                assert!(
                    head(&pair).distance(head(&prev)) * 240. < 9.,
                    "receiver head snapped at {t}"
                );
                assert!(pair[1].soles.iter().all(|sole| sole.y >= -0.001));
            }
            let [a, b] = [0, 1].map(|i| spacing::inner(&r[i], &pair[i]));
            for (i, one) in a.into_iter().flatten().enumerate() {
                for (j, two) in b.into_iter().flatten().enumerate() {
                    let (u, v) = one.nearest(two);
                    let gap = one.point(u).distance(two.point(v)) - one.radius - two.radius;
                    assert!(
                        gap >= -0.003,
                        "{pass:?} limb {i} into {j} by {} m at {t}",
                        -gap
                    );
                    let inside_arm = if pass.side() > 0. { 1 } else { 4 };
                    if tick == Clothesline::CONTACT * 8 && i == inside_arm && j == 13 {
                        assert!(gap < 0.037, "{pass:?}: forearm missed the torso by {gap}");
                        if pass.from_behind() {
                            let (_, turn) = r[1].torso(&pair[1]);
                            let relative = (one.point(u) - two.point(v)).dot(turn * V::Z);
                            assert!(
                                relative < -0.025,
                                "{pass:?}: forearm contact not on the back ({relative})"
                            );
                        }
                    }
                }
            }
            prev = pair;
        }
        if pass.from_behind() {
            let release = super::super::stumble::sample(bank, &r[1], 7.);
            let mut final_pose = prev[1];
            let [_, [x, z]] = pass.positions(f64::from(Clothesline::RELEASE));
            final_pose.frame.hips -= V::new(x, 0., z);
            assert!(final_pose.frame.hips.distance(release.frame.hips) < 1e-9);
            for (q, r) in final_pose.frame.q.into_iter().zip(release.frame.q) {
                assert!(
                    q.dot(r).abs() > 1. - 1e-9,
                    "stumble release orientation changed"
                );
            }
            assert!(final_pose
                .soles
                .into_iter()
                .zip(release.soles)
                .all(|(a, b)| a.distance(b) < 1e-9));
        }
    }

    #[test]
    fn running_strike_fits_both_rigs_on_both_sides() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        let bones = [player("kael"), player("lyra")];
        for attacker in ["kael", "lyra"] {
            for receiver in ["kael", "lyra"] {
                let cast =
                    [attacker, receiver].map(|name| rig(name, &bones[usize::from(name == "lyra")]));
                for gap in [Clothesline::MIN_GAP, 1080, 1260, 1460, Clothesline::MAX_GAP] {
                    for left in [false, true] {
                        let pass = Clothesline::new(gap, left).unwrap();
                        check_pass(&cast, &bank, pass);
                        check_pass(&cast, &bank, pass.rear());
                    }
                }
            }
        }
    }

    #[test]
    fn the_fall_settles_and_returns_to_the_same_pavement() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        for name in ["kael", "lyra"] {
            let bones = player(name);
            let body = rig(name, &bones);
            let mut prev = recovery(&bank, &body, 0.);
            for tick in 1..=u16::from(KNOCKDOWN_TICKS) * 8 {
                let t = f64::from(tick) / 8.;
                let p = recovery(&bank, &body, t);
                continuous(&p, &prev, t);
                let head = body.head_point(&p);
                assert!(p.soles.iter().all(|foot| foot.y >= -0.001));
                assert!(head.y >= 0.09 && head.distance(body.head_point(&prev)) * 240. < 9.);
                if tick == 176 {
                    assert!(head.y < 0.24);
                }
                prev = p;
            }
            assert!(body.head_point(&prev).y > 1.44);
        }
    }
}
