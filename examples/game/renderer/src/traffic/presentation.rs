//! Render-time suspension and dead reckoning between the 30 Hz poses.
//! The simulation is still the source of truth. Camera, model and rider
//! all consume the very same estimate, in continuous world coordinates.

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sample {
    pub point: [f64; 3],
    pub velocity: [f64; 3],
    pub heading: f64,
}

fn wrap(angle: f64) -> f64 {
    angle.sin().atan2(angle.cos())
}

#[derive(Default)]
pub(crate) struct Suspension {
    pub springs: super::springs::Springs,
    shown: Sample,
    last: Option<Sample>,
    rate: f64,
    age: f64,
}

impl Suspension {
    pub fn update(&mut self, actual: Sample, dt: f64, stretched: bool) -> Sample {
        let reset = self.last.is_none()
            || dt > 0.21
            || self
                .shown
                .point
                .iter()
                .zip(actual.point)
                .any(|(a, b)| (a - b).abs() > 2.2);
        let previous = self.last.replace(actual).unwrap_or(actual);
        if reset {
            self.springs = Default::default();
            self.shown = actual;
            self.rate = 0.;
            self.age = 0.;
            return actual;
        }
        let shown = &mut self.shown;
        if stretched {
            // A single 30 Hz command can take over a second to display
            // while room replies are late. Its simulation velocity is
            // still full speed. Integrating that velocity races past the
            // endpoint and then pulls the camera back on every step.
            self.age = 0.;
            self.rate = 0.;
            let follow = 1. - (-dt * 22.).exp();
            for i in 0..3 {
                let advance = (actual.point[i] - shown.point[i]) * follow;
                shown.point[i] += advance;
                let speed = (advance / dt.max(0.001)).clamp(-16., 16.);
                shown.velocity[i] += (speed - shown.velocity[i]) * follow;
            }
            shown.heading = wrap(shown.heading + wrap(actual.heading - shown.heading) * follow);
            return *shown;
        }
        let moved = previous.point != actual.point || previous.heading != actual.heading;
        self.age += dt;
        if moved {
            let span = self.age.max(1. / 37.);
            let yaw = (wrap(actual.heading - previous.heading) / span).clamp(-2.42, 2.42);
            self.rate += (yaw - self.rate) * (1. - (-span * 12.).exp());
            self.age = 0.;
        }
        // A repeated tick on a 120 Hz display is normal. Coast for two
        // ticks if delivery stalls and then settle onto the last sample.
        let rolling = (1. - (self.age - 0.05) * 14.).clamp(0., 1.);
        let speed = actual.velocity[0].hypot(actual.velocity[1]);
        let ease = 1. - (-dt * 16.).exp();
        let follow = 1. - (-dt * if speed < 0.15 { 20. } else { 9. }).exp();
        for i in 0..3 {
            let prior = shown.velocity[i];
            let brake = if (actual.velocity[i] - prior).abs() > 3. {
                1.
            } else {
                ease
            };
            shown.velocity[i] += (actual.velocity[i] - prior) * brake;
            let velocity = (prior + shown.velocity[i]) * 0.5;
            let predicted = shown.point[i] + velocity * dt * rolling;
            let error = actual.point[i] - predicted;
            shown.point[i] = predicted + error * if i == 2 { ease } else { follow };
        }
        let heading = shown.heading + self.rate * dt * rolling;
        shown.heading = wrap(heading + wrap(actual.heading - heading) * ease);
        *shown
    }
}

/// Ray from the camera target to a candidate eye in local (x, y, height)
/// coordinates. Leave room for the near plane in front of surviving walls.
/// A ray starting in the same masonry is left to the normal cutaway.
pub fn street_clearance<'a>(
    from: [f32; 3],
    delta: [f32; 3],
    solids: impl IntoIterator<Item = &'a game_sim::mobpit::city::CitySolid>,
    damage: &game_sim::mobpit::city::Damage,
) -> f32 {
    let mut limit = 1.0_f32;
    let inv = delta.map(|v| if v.abs() < 1e-6 { 1e6 } else { 1. / v });
    for p in solids {
        if p.top < from[2].min(from[2] + delta[2]) - 0.25
            || p.base > from[2].max(from[2] + delta[2]) + 0.25
        {
            continue;
        }
        let lo = [p.x0, p.y0, p.base];
        let hi = [p.x1, p.y1, p.top];
        let (mut enter, mut leave) = (0_f32, limit);
        for i in 0..3 {
            let a = (lo[i] - 0.22 - from[i]) * inv[i];
            let b = (hi[i] + 0.22 - from[i]) * inv[i];
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
            if enter >= leave {
                break;
            }
        }
        if enter > 0. && enter < leave && damage.stands(p.member) {
            limit = enter;
        }
    }
    limit
}

/// Fraction to dither from a foreground walker in third person. Intersect
/// a vertical body with each sight line at chest height. A margin around
/// the shoulders keeps the transition gradual when either person moves.
pub(crate) fn bystander_cutaway(
    [x, y, z]: [f64; 3],
    subjects: impl IntoIterator<Item = [f64; 3]>,
    [px, py, pz]: [f64; 3],
) -> f32 {
    use crate::locomotion::smooth;
    let mut fade = 0.0_f64;
    for [a, b, c] in subjects {
        let (dx, dz) = (a - x, c - z);
        let len = dx.hypot(dz);
        if len < 0.6 {
            continue;
        }
        let range = ((px - x) * dx + (pz - z) * dz) / len;
        if range <= 0. || range >= len {
            continue;
        }
        let line = y + (b + 1.03 - y) * range / len;
        let side = ((px - x) * dz - (pz - z) * dx).abs() / len;
        let across = smooth((0.78 - side) / 0.46);
        let below = smooth((py + 2.15 - line) / 0.48) * smooth((line - py + 0.1) / 0.42);
        let closer = smooth((len - range) / 0.65);
        fade = fade.max(across * below * closer);
    }
    (fade * 0.9) as f32
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_people_crossing_a_fighters_sight_line_fade() {
        let test = |p| super::bystander_cutaway([0., 2., 0.], [[0., 0., 4.], [2., 0., 5.]], p);
        for p in [[0., 0., 2.], [1.2, 0., 3.]] {
            assert!(test(p) > 0.86);
        }
        for p in [[-1., 0., 2.], [0., 0., 4.5], [1., 3., 2.5], [0., 0., -1.]] {
            assert_eq!(test(p), 0.);
        }
        assert!((0.05..0.85).contains(&test([-0.57, 0., 2.])));
    }
    #[test]
    fn releasing_a_target_keeps_the_player_visible() {
        let eye = [0., 2., 0.];
        let (player, opponent) = ([0., 0., 4.], [2., 0., 5.]);
        let walker = [0., 0., 2.];
        let watching = super::bystander_cutaway(eye, [player, opponent], walker);
        assert!(watching > 0.86);
        assert_eq!(watching, super::bystander_cutaway(eye, [player], walker));
        assert_eq!(super::bystander_cutaway(eye, [player], [1.2, 0., 3.]), 0.);
    }

    use super::*;
    #[test]
    fn door_camera_avoids_walls_but_can_see_above_and_past_them() {
        use game_sim::mobpit::city::{CitySolid, Damage};
        let wall = CitySolid {
            x0: 5.,
            x1: 5.28,
            y0: 5.,
            y1: 13.,
            base: 0.,
            top: 3.,
            member: 0,
        };
        let scale = |a, b| street_clearance(a, b, &[wall], &Damage::default());
        for (start, delta) in [
            ([3., 9., 1.], [4., 0., 1.]),
            ([7.28, 9., 1.], [-4., 0., 1.]),
        ] {
            assert!((scale(start, delta) - 0.445).abs() < 1e-4);
        }
        for (start, delta) in [
            ([3., 9., 1.], [1., 0., 0.]),
            ([3., 9., 1.], [3., 0., 6.]),
            ([3., 9., 1.], [0., 6., 0.]),
            ([3., 2., 1.], [4., 0., 1.]),
        ] {
            assert_eq!(scale(start, delta), 1.);
        }
    }

    #[test]
    fn a_repeated_tick_does_not_stutter_or_jump_at_a_block_boundary() {
        for hz in [60, 90, 120, 144] {
            let dt = 1. / f64::from(hz);
            let mut filter = Suspension::default();
            let mut previous = 0.;
            let mut worst = 0f64;
            let mut last = Sample::default();
            for i in 0..hz * 3 {
                let time = f64::from(i * 30 / hz) / 30.;
                last = Sample {
                    point: [800. + time * 14., -2400., 0.],
                    velocity: [14., 0., 0.],
                    heading: wrap(2.9 + time * 0.4),
                };
                let sample = filter.update(last, dt, false);
                if i > hz / 2 {
                    let stride = (sample.point[0] - previous) / (14. * dt);
                    worst = worst.max((stride - 1.).abs());
                    assert!((sample.point[0] - last.point[0]).abs() < 0.35);
                    assert!(wrap(sample.heading - last.heading).abs() < 0.04);
                }
                previous = sample.point[0];
            }
            assert!(worst < 0.17, "{hz} Hz variation {worst}");
            for _ in 0..hz {
                filter.update(last, dt, false);
            }
            assert!((filter.shown.point[0] - last.point[0]).abs() < 0.001);
        }
    }
    #[test]
    fn slowed_replay_never_drives_beyond_a_command_or_rolls_back_toward_it() {
        for speed in [-4.7_f64, 14.9] {
            let step = speed / 30.;
            let mut filter = Suspension::default();
            let mut last = -2400.;
            for i in 0..=360 {
                let goal = -2400. + step * (f64::from(i) / 82.).min(3.);
                let pose = filter.update(
                    Sample {
                        point: [800., goal, 0.],
                        velocity: [0., speed, 0.],
                        heading: 1.57,
                    },
                    1. / 60.,
                    true,
                );
                assert!((pose.point[1] - last) * speed >= 0.);
                assert!((goal - pose.point[1]) * speed >= 0.);
                last = pose.point[1];
            }
            assert!((last - (-2400. + 3. * step)).abs() < 1e-5);
            assert!(filter.shown.velocity[1].abs() < 1e-4);
        }
    }

    #[test]
    fn a_teleport_or_a_suspended_tab_resets_the_estimate() {
        let mut suspension = Suspension::default();
        let v = Sample {
            velocity: [13., 0., 0.],
            ..Default::default()
        };
        suspension.update(v, 0., false);
        for (dt, x) in [(0.016, 124.), (2., 125.)] {
            let new = Sample {
                point: [x, 0., 0.],
                ..v
            };
            assert_eq!(suspension.update(new, dt, false).point, new.point);
        }
    }
}
