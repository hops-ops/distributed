//! From the last running stride to a two-hand plant, then back to guard.
//! The room owns the horizontal skid. Remove both partners' offsets from
//! the sprawl so the fall stays on the same pedestrian root.
use super::{guard, knockout, smooth, Bank, Body, Pose, Take, PI, Q};
use crate::motion_bank::Clip;
use game_sim::mobpit::fight::STUMBLE_TICKS;

pub(crate) fn sample(bank: &Bank, rig: &Body<'_>, t: f64) -> Pose {
    let mut runner = Pose::new(Clip::Run.sample(0.26 + t.min(10.) * 0.055), 0.37);
    let mut catch = Pose::new(
        bank.sample(Take::Sprawl, true, 0.68 * smooth((t - 4.) / 12.)),
        0.045,
    );
    catch.turn(PI);
    let mut crouch = Pose::new(bank.sample(Take::Sprawl, false, 0.), 0.23);
    catch.frame.hips.z = 0.;
    crouch.frame.hips.z = 0.;
    runner.mix(&catch, smooth(t / 10.));
    runner.mix(&crouch, smooth((t - 22.) / 14.));
    runner.mix(
        &guard(bank, 0.),
        smooth((t - 32.) / (f64::from(STUMBLE_TICKS) - 32.)),
    );
    runner.strain = 0.82 * smooth(t / 9.) * smooth((38. - t) / 20.);
    runner.frame.hips.y *= rig.scale();

    // Bend into the catch before extending the arms. Otherwise the
    // trailing shoulder can be further from the ground than an arm length.
    let weight = smooth((t - 7.) / 5.) * smooth((29. - t) / 6.);
    let hips = runner.frame.q[0];
    runner.frame.q[1] =
        hips.inverse() * Q::from_rotation_x(0.17 * weight) * hips * runner.frame.q[1];
    crate::anatomy::constrain(&mut runner.frame, rig.arms, rig.legs);
    knockout::ground(rig, &mut runner, true);
    if weight > 0. {
        for i in 0..2 {
            let arm = rig.arm(&runner, i);
            let palm = arm.hand + arm.wrist * arm.grip;
            let target = palm.with_y(0.038).with_z(arm.socket.z + 0.21 * rig.scale());
            // Ease into extension. A hard reach limit makes an elbow
            // pop as the descending shoulders bring the road into reach.
            let span = rig.arms.upper[i].length() + rig.arms.fore[i].length();
            let reach = target - arm.wrist * arm.grip - arm.socket;
            let excess = (reach.length() - 0.89 * span).max(0.);
            let cushion = 0.09 * span;
            let correction = excess - cushion * (1. - (-excess / cushion).exp());
            rig.reach(
                &mut runner,
                i,
                target - reach.normalize() * correction,
                weight,
                false,
            );
        }
        rig.brace(&mut runner);
        crate::anatomy::constrain(&mut runner.frame, rig.arms, rig.legs);
        knockout::ground(rig, &mut runner, true);
    }
    runner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rig_fixture::player, sparring::tests::rig};

    #[test]
    fn pedestrian_catches_the_fall_before_standing_up() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        for name in ["kael", "lyra"] {
            let bones = player(name);
            let body = rig(name, &bones);
            let mut last = None;
            let mut joints: Option<crate::motion_bank::Frame> = None;
            for frame in 0..=u16::from(STUMBLE_TICKS) * 8 {
                let t = f64::from(frame) / 8.;
                let pose = sample(&bank, &body, t);
                let palm = |i| {
                    let a = body.arm(&pose, i);
                    a.hand + a.wrist * a.grip
                };
                let head = body.head_point(&pose);
                let points = [head, palm(0), palm(1)];
                assert!(head.y >= 0.35 && pose.soles.iter().all(|p| p.y > -0.001));
                if (14.0..=22.0).contains(&t) {
                    assert!(head.y <= 0.53);
                    for i in 0..2 {
                        let arm = body.arm(&pose, i);
                        assert!(
                            (0.018..0.048).contains(&palm(i).y),
                            "{name} hand {i} at {t}"
                        );
                        assert!(
                            arm.hand.distance(arm.socket)
                                < body.arms.upper[i].length() + body.arms.fore[i].length() - 0.012,
                            "{name} locked elbow at {t}"
                        );
                    }
                }
                if frame == 0 || frame == u16::from(STUMBLE_TICKS) * 8 {
                    assert!(head.y > 1.44);
                }
                if let Some(prev) = last {
                    for (p, q) in points.iter().zip(prev) {
                        assert!(
                            p.distance(q) * 240. < 6.0,
                            "{name} head or wrist snapped at {t}"
                        );
                    }
                }
                if let Some(prev) = joints {
                    for (i, (q, r)) in pose.frame.q.into_iter().zip(prev.q).enumerate() {
                        assert!(q.dot(r).abs() > 0.998, "{name} joint {i} snapped at {t}");
                    }
                }
                joints = Some(pose.frame);
                last = Some(points);
            }
        }
    }
}
