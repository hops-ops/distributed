//! Original Irish whip: take the wrist, turn the bound pair, send the
//! receiver into the run-out, and release before the receiver turns back.
use super::{bank::Take, contact::Stance};
use super::{smooth, Bank, Body, Exchange, Hand, Pose, PI, Q, V};
use crate::motion_bank::Clip;

const RELEASE: f64 = 22.;
const END: f64 = 36.;

struct Placement {
    root: V,
    yaw: f64,
}

fn reverse(pair: Exchange) -> bool {
    pair.whip_direction != 0 && pair.whip_direction != pair.sign
}

fn turn_start(pair: Exchange) -> f64 {
    if reverse(pair) {
        9.
    } else {
        4.
    }
}

fn hermite(from: f64, to: f64, start_speed: f64, end_speed: f64, span: f64, t: f64) -> f64 {
    let u = (t / span).clamp(0., 1.);
    let u2 = u * u;
    let u3 = u2 * u;
    from * (2. * u3 - 3. * u2 + 1.)
        + start_speed * span * (u3 - 2. * u2 + u)
        + to * (-2. * u3 + 3. * u2)
        + end_speed * span * (u3 - u2)
}

fn placement(pair: Exchange, second: bool, t: f64) -> Placement {
    let t = t.clamp(0., END);
    let start = turn_start(pair);
    let rotate = if reverse(pair) {
        PI * smooth((t - 0.5) / 11.5)
    } else {
        0.16 * (PI * smooth((t - 2.) / 20.)).sin()
    };
    let base = if pair.sign < 0 { PI } else { 0. } + rotate;
    let swing = smooth((t - start) / (RELEASE - start));
    let settle = smooth((t - RELEASE) / (END - RELEASE));
    let (x, z, yaw) = if second {
        let z = if t < start {
            0.198 + (0.17 - 0.198) * smooth(t / start)
        } else if t < RELEASE {
            hermite(0.17, 0.56, 0., 0.075, RELEASE - start, t - start)
        } else {
            hermite(0.56, 1.60, 0.075, 0., END - RELEASE, t - RELEASE)
        };
        // Turn down the line of the throw before releasing the wrist.
        // The receiver stumbles forward, then turns to face the lead.
        // Put the gripped right shoulder on the trailing side. Stay
        // side-on during the pull, then face the run as the grip opens.
        let spin = 1. - 0.55 * smooth((t - start) / (17. - start)) - 0.45 * smooth((t - 19.) / 7.);
        let back = smooth((t - 29.) / 7.);
        (
            -0.094 * (1. - smooth(t / 7.)) + 0.14 * swing * (1. - settle),
            z,
            base + PI * (back - spin),
        )
    } else {
        (
            0.089 * (1. - smooth(t / 7.)) - 0.06 * swing * (1. - settle),
            -0.38 + 0.095 * swing * (1. - settle) - 0.02 * smooth(t / END),
            base,
        )
    };
    // Landing is a simulation-owned boundary. Spread its displacement
    // over the turn, while the grip and both pairs of feet can follow it.
    let center = f64::from(pair.center) / 1000.
        + f64::from(pair.landing().adjustment) / 1000. * smooth(t / RELEASE);
    Placement {
        root: Q::from_rotation_y(base) * V::new(x, 0., z) + V::Z * center,
        yaw,
    }
}

pub(super) fn grip_weight(t: f64) -> f64 {
    smooth(t / 4.) * smooth((RELEASE - t) / 3.)
}

pub(super) fn pose(bank: &Bank, pair: Exchange, who: usize, t: f64) -> Pose {
    let second = who != pair.lead;
    let place = placement(pair, second, t);
    let mut frame = bank.sample(Take::Clinch, second, 0.34);
    if second {
        // The second authored role starts facing -Z. Blend its local
        // pose with the forward gait before applying the stage turn.
        frame.q[0] = Q::from_rotation_y(-PI) * frame.q[0];
        let stride = Clip::Run.sample((t - 16.) / 12.);
        frame.blend(&stride, smooth((t - 15.) / 9.));
        let guard = super::guard(bank, 0.).frame;
        frame.blend(&guard, smooth((t - 29.) / 7.));
        let stumble = smooth((t - 16.) / 6.) * smooth((31. - t) / 7.);
        frame.q[1] *= Q::from_rotation_x(0.16 * stumble);
        frame.q[3] *= Q::from_rotation_z(0.12 * (PI * (t - 22.) / 7.).sin() * stumble);
        frame.hips.y -= 0.045 * stumble;
    } else {
        let guard = super::guard(bank, 0.).frame;
        frame.blend(&guard, smooth((t - 18.) / 18.));
        let pull = smooth((t - turn_start(pair)) / 9.) * smooth((27. - t) / 7.);
        frame.q[2] *= Q::from_rotation_y(0.20 * pull);
        frame.q[3] *= Q::from_rotation_x(0.12 * pull);
        frame.hips.y -= 0.04 * pull;
    }
    frame.hips.x = place.root.x;
    frame.hips.z = place.root.z;
    frame.q[0] = Q::from_rotation_y(place.yaw) * frame.q[0];
    let mut pose = Pose::new(frame, 0.30 * (1. - smooth((t - 8.) / 14.)));
    let ready = smooth((t - 30.) / 6.);
    for hand in &mut pose.hands {
        hand.blend(Hand::striking(), ready);
    }
    pose.strain = 0.2 + 0.55 * smooth(t / 12.) * smooth((END - t) / 10.);
    pose
}

fn initial_foot(bank: &Bank, pair: Exchange, who: usize, rig: &Body<'_>, side: usize) -> (V, Q) {
    let start = pose(bank, pair, who, 0.);
    let mut hips = start.frame.hips;
    hips.y *= rig.scale();
    let q = start.frame.q;
    let leg = rig.legs[side];
    let k = 14 + 4 * side;
    let thigh = q[0] * q[k];
    let shin = thigh * q[k + 1];
    let shoe = shin * q[k + 2];
    let ankle = rig.rest + hips + q[0] * leg.socket + thigh * leg.thigh + shin * leg.shin;
    (ankle.with_y(-rig.sole(side, V::ZERO, shoe).y), shoe)
}

fn footfall(pair: Exchange, second: bool, rig: &Body<'_>, side: usize, contact: f64) -> (V, Q) {
    let stop = contact >= 30.;
    let at = placement(
        pair,
        second,
        if stop { END } else { (contact + 2.).min(END) },
    );
    let heading = if stop {
        at.yaw
    } else {
        placement(pair, second, contact).yaw
    };
    let run = f64::from(second) * smooth((contact - 18.) / 6.) * smooth((34. - contact) / 6.);
    let direction = if side == 0 { -1. } else { 1. };
    let offset = V::new(
        direction * (0.135 - 0.040 * run),
        0.,
        (if side == 0 { -0.28 } else { 0.215 }) * (1. - run),
    ) * rig.scale();
    let turn = Q::from_rotation_y(heading);
    let shoe = turn * Q::from_rotation_y((if side == 0 { -0.96 } else { -0.10 }) * (1. - run));
    let at = at.root + turn * offset;
    (at.with_y(-rig.sole(side, V::ZERO, shoe).y), shoe)
}

/// Each foot owns a material contact point for the other foot's swing.
/// Compute the contact points from the whip trajectory, independent of
/// frame rate, and fit the two-link legs to those stage-space anchors.
pub(super) fn plant(
    bank: &Bank,
    pair: Exchange,
    who: usize,
    rig: &Body<'_>,
    pose: &mut Pose,
    t: f64,
) {
    let t = t.clamp(0., END);
    let second = who != pair.lead;
    let goals = [0, 1].map(|side| {
        let first = side as f64 * 6.;
        let initial = || initial_foot(bank, pair, who, rig, side);
        if t <= first {
            return initial();
        }
        let step = ((t - first) / 12.).floor();
        let start = first + step * 12.;
        let (from, past) = if step == 0. {
            initial()
        } else {
            footfall(pair, second, rig, side, start - 6.)
        };
        let (to, next) = footfall(pair, second, rig, side, start + 6.);
        let phase = ((t - start) / 6.).clamp(0., 1.);
        let u = smooth(phase);
        let shoe = past.slerp(next, u);
        let lift = (PI * phase).sin() * (0.05 + 0.19 * from.distance(to).min(0.40));
        let goal = from
            .lerp(to, u)
            .with_y(-rig.sole(side, V::ZERO, shoe).y + lift);
        (goal, shoe)
    });
    let stance = Stance {
        base: Q::from_rotation_y(placement(pair, second, t).yaw),
        ankles: goals.map(|(at, _)| at),
        shoes: goals.map(|(_, shoe)| shoe),
    };
    let weight = smooth(t / 4.);
    rig.settle(pose, &stance, weight);
    rig.plant(pose, &stance, weight);
    ground(rig, pose);
}

// The whip is a series of planted steps, even while both roots turn.
// Remove the residual lift introduced by the anatomical leg limits.
pub(super) fn ground(rig: &Body<'_>, pose: &mut Pose) {
    rig.floor(pose);
    let lift = pose.soles[0].y.min(pose.soles[1].y).max(0.);
    pose.frame.hips.y -= lift;
    rig.floor(pose);
}

#[cfg(test)]
#[test]
fn whip_keeps_both_directions_inside_the_mat_and_matches_landing() {
    use super::Action;
    for center in [-2350, 0, 2350] {
        for sign in [-1, 1] {
            for direction in [-1, 1] {
                let pair = Exchange {
                    lead: 0,
                    action: Action::Whip,
                    age: 0,
                    center,
                    sign,
                    counter: false,
                    whip_direction: direction,
                };
                for f in 0..=288 {
                    let t = f64::from(f) / 8.;
                    for second in [false, true] {
                        let at = placement(pair, second, t);
                        assert!(
                            at.root.z.abs() <= 2.751,
                            "whip left mat at {t}: {:?}",
                            at.root
                        );
                    }
                }
                let mid = center + 600 * direction + pair.landing().adjustment;
                for second in [false, true] {
                    let expected =
                        f64::from(mid + if second { 1000 } else { -1000 } * direction) / 1000.;
                    let end = placement(pair, second, END);
                    assert!((end.root.z - expected).abs() < 1e-8);
                    assert!(end.root.x.abs() < 1e-8);
                }
            }
        }
    }
}
