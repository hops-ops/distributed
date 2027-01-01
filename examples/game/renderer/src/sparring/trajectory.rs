//! Fit two 60 Hz endpoints per simulation tick. Refine their midpoints
//! twice, then test the finished path for fast pivots and crossings. The
//! draw call samples that path without advancing IK or collision history.
use super::{armed, knockout, spacing, Body, Bout, Pose, Q};
use game_sim::mobpit::sparring::{Action, HZ};

type Pair = [Pose; 2];
const HALF: usize = 4;
const STEPS: usize = 2 * HALF;
const DT: f64 = 1. / STEPS as f64;

#[derive(Clone)]
pub(super) struct Trajectory([Pair; STEPS + 1]);

impl Trajectory {
    pub(super) fn new(start: Pair) -> Self {
        Self([start; STEPS + 1])
    }

    pub(super) fn sample(&self, rigs: &[Body<'_>; 2], alpha: f64) -> Pair {
        let step = alpha.clamp(0., 1.) * STEPS as f64;
        let i = step as usize;
        if step.fract() == 0. {
            return self.0[i];
        }
        Self::between(self.0[i], self.0[i + 1], rigs, step.fract(), DT)
    }

    pub(super) fn advance(
        &mut self,
        start: Pair,
        rigs: &[Body<'_>; 2],
        bout: &Bout,
        fall: Option<&knockout::Fall>,
        solve: impl Fn(f64, &Pair) -> Pair,
    ) {
        let frames = &mut self.0;
        if bout.hit_stop > 0 || bout.winner.is_some() {
            frames.fill(start);
            return;
        }
        frames[0] = start;
        for first in [0, HALF] {
            let end = first + HALF;
            frames[end] = solve(end as f64 * DT, &frames[first]);
            // The quarter points depend on the corrected midpoint.
            for (offset, span, weight) in [(2, 2, 1.), (1, 1, 0.65), (3, 1, 0.65)] {
                let i = first + offset;
                let mut center = Self::between(
                    frames[i - span],
                    frames[i + span],
                    rigs,
                    0.5,
                    2. * span as f64 * DT,
                );
                if let Some(fall) = fall {
                    knockout::clearance(&mut center, rigs, bout, None, i as f64 * DT, fall);
                } else if bout.armed {
                    armed::clearance(&mut center, rigs, bout);
                } else {
                    spacing::finish(&mut center, rigs, bout, i as f64 * DT, weight);
                }
                frames[i] = center;
            }
            for i in first + 1..=end {
                // At i < HALF the matching sample one 60 Hz frame back
                // is still in the untouched half of the previous tick.
                let older = &frames[(i + HALF) % STEPS];
                let last = &frames[i - 1];
                let mut next = frames[i];
                for _ in 0..6 {
                    Self::pace(older, last, &mut next, rigs);
                    if let Some(fall) = fall {
                        if !spacing::residual(&mut next, last, rigs) {
                            break;
                        }
                        if bout.armed {
                            armed::clearance(&mut next, rigs, bout);
                        }
                        knockout::ground(
                            &rigs[fall.receiver],
                            &mut next[fall.receiver],
                            fall.settled(bout.tick, i as f64 * DT),
                        );
                    } else if bout.armed || !spacing::residual(&mut next, last, rigs) {
                        break;
                    }
                }
                if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Mount) {
                    rigs[pair.lead].kneel(&mut next[pair.lead]);
                }
                frames[i] = next;
            }
        }
    }

    /// The final contact pass can add elbow or ankle rotation, especially
    /// on a short rig meeting a tall one. Pace the actual outfit on the same
    /// 240 Hz path as the reference rig, never from the last display frame.
    pub(super) fn fit(
        &mut self,
        source: &Self,
        rigs: &[Body<'_>; 2],
        bout: &Bout,
        scales: [super::V; 2],
    ) {
        let last = self.0[STEPS];
        if bout.hit_stop > 0 || bout.winner.is_some() {
            self.0.fill(last);
            return;
        }
        self.0[0] = last;
        for i in 1..=STEPS {
            let mut next = source.0[i];
            super::fit_outfits(rigs, &mut next, scales);
            Self::pace(&self.0[(i + HALF) % STEPS], &self.0[i - 1], &mut next, rigs);
            if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Mount) {
                rigs[pair.lead].kneel(&mut next[pair.lead]);
            }
            self.0[i] = next;
        }
    }

    // Pacing after fitting matters. Root travel, trunk rotation, elbow
    // flexion and clearance can add even when each local angle is smooth.
    // Both performers advance together so the hand keeps its moving grip.
    fn pace(old: &Pair, last: &Pair, next: &mut Pair, rigs: &[Body<'_>; 2]) {
        // Keep a little travel in reserve for fingertips past the palm.
        const TRAVEL: f64 = 0.073;
        const TURN: f64 = 0.215;
        let mut cost = 1_f64;
        for i in 0..2 {
            let a = spacing::inner(&rigs[i], &last[i]);
            let b = spacing::inner(&rigs[i], &next[i]);
            for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
                let distance_sq = x.a.distance_squared(y.a).max(x.b.distance_squared(y.b));
                cost = cost.max(distance_sq / (TRAVEL * TRAVEL));
            }
            for (&x, &y) in last[i].frame.q.iter().zip(&next[i].frame.q) {
                if x.dot(y).abs() < (TURN * 0.5).cos() {
                    cost = cost.max((x.angle_between(y) / TURN).powi(2));
                }
            }
            for side in 0..2 {
                let chains = [
                    (7 + side * 4, rigs[i].arms.upper[side]),
                    (14 + side * 4, rigs[i].legs[side].thigh),
                ];
                for (k, bone) in chains {
                    let axis = bone.normalize();
                    let baked = |p: &Pose| {
                        let q = &p.frame.q;
                        let ([swing, hinge], _) = crate::twist::bake_pair(axis, q[k], q[k + 1]);
                        [swing, hinge, q[k + 2]]
                    };
                    cost = cost.max(turn_cost(baked(&old[i]), baked(&last[i]), baked(&next[i])));
                }
            }
        }
        if cost > 1. {
            // Keep effect clocks on simulation time, including hit stop.
            let allowed = Self::between(*last, *next, rigs, 0.98 / cost.sqrt(), DT);
            for (goal, p) in next.iter_mut().zip(allowed) {
                goal.frame = p.frame;
                goal.soles = p.soles;
            }
        }
    }

    fn between(mut pose: Pair, next: Pair, rigs: &[Body<'_>; 2], t: f64, span: f64) -> Pair {
        for i in 0..2 {
            let p = &mut pose[i];
            let from = p.frame.q;
            p.mix(&next[i], t);
            let rig = &rigs[i];
            for side in 0..2 {
                let arm = crate::anatomy::Limb::arm(rig.arms.upper[side], rig.arms.fore[side]);
                let leg = crate::anatomy::Limb::leg(rig.legs[side]);
                for (k, limb) in [(7 + side * 4, arm), (14 + side * 4, leg)] {
                    let q = limb.between(&from[k..], &next[i].frame.q[k..], t);
                    p.frame.q[k..k + 3].copy_from_slice(&q);
                }
            }
            let delta = t * span / f64::from(HZ);
            for clock in [&mut p.sweep, &mut p.shield_impact].into_iter().flatten() {
                clock.0 += delta;
            }
            rigs[i].floor(p);
        }
        pose
    }
}

// Bound the angle over a rolling 60 Hz window. A fast change of direction
// within the window may be safe. Slow only motion away from the old pose.
fn turn_cost(origin: [Q; 3], last: [Q; 3], next: [Q; 3]) -> f64 {
    const MAX_TURN: f64 = 0.635;
    let mut cost = 1_f64;
    for ((o, a), b) in origin.into_iter().zip(last).zip(next) {
        if o.dot(b).abs() >= (MAX_TURN * 0.5).cos() {
            continue;
        }
        let finish = o.angle_between(b);
        let start = o.angle_between(a);
        if finish > start {
            // Always permit a small step if the previous correction has
            // already consumed the angular budget. Never lock a joint.
            let rate = (finish - start) / (MAX_TURN - start).max(0.002);
            cost = cost.max(rate.min(20.).powi(2));
        }
    }
    cost
}
