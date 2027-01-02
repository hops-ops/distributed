//! Walking turns the model. Paired motion turns the hips inside a
//! shared model frame. Interpolating each rotation separately can add
//! two half turns, even when the character already faces the right way.
use super::{smooth, Quaternion, Vector3};

/// Rigid pose in the actor's coordinates. The child offset already
/// includes the model's scale and the imported skeleton's basis.
#[derive(Clone, Copy)]
pub(crate) struct Root {
    pub at: Vector3,
    pub q: Quaternion,
}

impl Root {
    pub fn compose(self, child: Self) -> Self {
        Self {
            at: self.at + self.q * child.at,
            q: (self.q * child.q).normalize(),
        }
    }

    /// Keep the new leg and spine solve intact. Adjust the outer mount
    /// so that the displayed hip follows a single rotation and a straight
    /// segment to the new pose, even when the body swaps sides.
    fn blend_mount(self, mount: Self, hips: Self, weight: f64, turn: f64) -> Self {
        let target = mount.compose(hips);
        let q = (self.q.slerp(target.q, turn) * hips.q.conjugate()).normalize();
        Self {
            at: self.at.lerp(target.at, weight) - q * hips.at,
            q,
        }
    }
}

/// Ease from the displayed pelvis into the moving pose. Reusing the
/// last displayed orientation keeps the turn on the same side when
/// an approaching target moves across the half-turn boundary.
pub(crate) struct Turn {
    displayed: Root,
    first: bool,
    duration: f64,
    elapsed: f64,
    // The walking heading can change after the first frame. A limit
    // on exiting the pair keeps a U-turn from snapping at the end of
    // the blend. A new attack always takes over at once.
    exit_limit: Option<f64>,
    pub weight: f64,
}

impl Turn {
    pub fn new(displayed: Root, entering: bool) -> Self {
        Self {
            displayed,
            first: true,
            duration: if entering { 0.11 } else { 0.17 },
            elapsed: 0.,
            exit_limit: (!entering).then_some(0.),
            weight: 0.,
        }
    }

    /// Return true when the new pose can take over completely. A stall
    /// before the first pose arrived is not time spent turning.
    pub fn advance(&mut self, dt: f64) -> bool {
        let limit = if self.first { 1. / 60. } else { 0.05 };
        let dt = dt.clamp(0., limit);
        self.elapsed += dt;
        if let Some(limit) = &mut self.exit_limit {
            // Allow about a quarter second for a full U-turn.
            *limit = 13. * dt;
        }
        self.elapsed >= self.duration && self.exit_limit.is_none()
    }

    pub fn fit(&mut self, mount: Root, hips: Root) -> Root {
        let arc = 2.
            * self
                .displayed
                .q
                .dot(mount.compose(hips).q)
                .abs()
                .min(1.)
                .acos();
        if self.first {
            self.first = false;
            // Turning all the way around takes just under seven ticks,
            // leaving room before the grab closes on tick ten.
            self.duration = self.duration.max(0.225 * arc / super::PI);
        }
        let weight = smooth(self.elapsed / self.duration);
        // Apply only this frame's share of the remaining angle. For a
        // stationary destination this is exactly the original smoothstep.
        let step = if weight >= 1. {
            1.
        } else {
            (weight - self.weight) / (1. - self.weight)
        };
        // Finish the stride, standing up and releasing the hands on
        // time even if the pelvis has a little farther to turn.
        let turn = match self.exit_limit {
            Some(limit) if arc * step > limit => limit / arc,
            _ => {
                if weight >= 1. {
                    self.exit_limit = None;
                }
                step
            }
        };
        let pose = self.displayed.blend_mount(mount, hips, step, turn);
        self.displayed = pose.compose(hips);
        self.weight = weight;
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn pose(angle: f64) -> Root {
        Root {
            at: Vector3::ZERO,
            q: Quaternion::from_rotation_y(angle),
        }
    }

    #[test]
    fn a_pedestrian_can_face_a_grab_without_reversing_mid_turn() {
        for hz in [24., 30., 60., 90., 120., 240.] {
            for side in [-1., 1.] {
                let hips = pose(side * FRAC_PI_2);
                let mut turn = Turn::new(pose(0.), true);
                let mut last = 0.;
                let mut elapsed = 0.;
                for i in 0..100 {
                    // First frame after a late update, then a moving grip
                    // which crosses directly behind the person turning.
                    let dt = if i == 0 { 0.16 } else { 1. / hz };
                    let yaw = side * (PI - 0.035 + 0.06 * smooth(elapsed / 0.16));
                    let mount = pose(yaw - side * FRAC_PI_2);
                    let done = turn.advance(dt);
                    let shown = if done { mount } else { turn.fit(mount, hips) };
                    let facing = shown.compose(hips).q * Vector3::Z;
                    let angle = side * facing.x.atan2(facing.z);
                    let delta = crate::locomotion::within_a_turn(angle - last);
                    assert!(
                        (-1e-8..=23. * dt.min(1. / 24.)).contains(&delta),
                        "{hz} Hz frame {i} moved {delta}"
                    );
                    if i == 0 {
                        assert!(delta < 0.06, "skipped the opening turn");
                    }
                    last += delta;
                    if done {
                        assert!((last - yaw.abs()).abs() < 1e-9);
                        assert!(elapsed < 7. / 30.);
                        break;
                    }
                    elapsed += 1. / hz;
                }
                assert!(last > PI);
            }
        }
    }

    #[test]
    fn peeling_off_a_slam_can_turn_back_without_whipping_the_hips_around() {
        // The first walking frame can still face the old grip. The
        // predicted heading then turns toward a second person behind us.
        for hz in [24., 30., 60., 90., 120., 240.] {
            for sign in [-1., 1.] {
                let dt = 1. / hz;
                let mut turn = Turn::new(pose(0.), false);
                let mut last = 0.;
                for i in 0..100 {
                    let target = (22. * dt * f64::from(i)).min(PI);
                    let mut mount = pose(sign * target);
                    mount.at.y = 0.35;
                    let done = turn.advance(dt);
                    let shown = if done {
                        mount
                    } else {
                        turn.fit(mount, pose(0.))
                    };
                    let facing = shown.q * Vector3::Z;
                    let delta =
                        crate::locomotion::within_a_turn(sign * facing.x.atan2(facing.z) - last);
                    assert!(
                        (-1e-8..=13. * dt + 1e-8).contains(&delta),
                        "{hz} Hz frame {i} turned {:.1} rad/s",
                        delta / dt
                    );
                    // Finish standing on time even while the turn continues.
                    if dt * f64::from(i) > 0.20 {
                        assert!((shown.at.y - 0.35).abs() < 1e-8);
                    }
                    last += delta;
                    if done {
                        assert!(dt * f64::from(i) < 0.39);
                        break;
                    }
                }
                assert!(turn.exit_limit.is_none());
                assert!((last - PI).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn resuming_a_paused_pose_only_discounts_the_first_frame() {
        let mut turn = Turn::new(pose(0.), true);
        assert!(!turn.advance(0.));
        turn.fit(pose(PI), pose(0.));
        for _ in 1..6 {
            assert!(!turn.advance(1. / 24.));
            turn.fit(pose(PI), pose(0.));
        }
        assert!(turn.advance(1. / 24.));
    }

    #[test]
    fn a_small_adjustment_keeps_the_short_entry_and_exact_pose() {
        let mut turn = Turn::new(pose(0.), true);
        let destination = pose(0.45);
        let hips = pose(0.13);
        for frame in 1..=6 {
            assert!(!turn.advance(1. / 60.));
            let mount = turn.fit(destination, hips);
            let expected = pose(0.58 * smooth(frame as f64 / 6.6));
            assert!(mount.compose(hips).q.dot(expected.q).abs() > 1. - 1e-9);
        }
        assert!(turn.advance(1. / 60.));
    }

    #[test]
    fn switching_from_a_sidestep_to_either_side_never_spins_the_pelvis() {
        let hip = |r: f64, x: f64| Root {
            at: Vector3::new(x, 0.93, 0.02),
            q: Quaternion::from_rotation_y(FRAC_PI_2 + r) * Quaternion::from_rotation_x(0.12),
        };
        let mount = |r: f64| Root {
            at: Vector3::ZERO,
            q: Quaternion::from_rotation_y(r),
        };
        for facing in [-PI + 0.02, -1.35, 0., 1.35, PI - 0.02] {
            for offset in [-0.92, -0.04, 0., 0.04, 0.92] {
                for side in [0., PI, -PI] {
                    let walk = mount(facing);
                    let before = hip(0., 0.067);
                    let shared = mount(facing + offset - side);
                    let paired = hip(side, -0.084);
                    for (first, start, last, end) in [
                        (walk, before, shared, paired),
                        (shared, paired, walk, before),
                    ] {
                        let a = first.compose(start);
                        let b = last.compose(end);
                        let mut prev = a;
                        for i in 0..=40 {
                            let w = i as f64 / 40.;
                            let visible = a.blend_mount(last, end, w, w).compose(end);
                            assert!(visible.at.distance(a.at.lerp(b.at, w)) < 1e-9);
                            assert!(visible.q.dot(prev.q).abs() > 0.9999);
                            prev = visible;
                        }
                        assert!(prev.q.dot(b.q).abs() > 1. - 1e-10);
                    }
                }
            }
        }
    }
}
