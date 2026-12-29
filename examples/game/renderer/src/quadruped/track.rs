//! Smooth the animal in room coordinates. An owner and its relative
//! companion offset can arrive on different frames. Filtering the offset
//! alone would still move a planted foot every time the owner catches up.
use super::placement::Root;
use game_sim::mobpit::companion::{GroundPose, CHARGE, FLIGHT, POUNCE, STRIKE};
use glam::{DVec2, DVec3};

pub(crate) struct Track {
    pub root: Root,
    height: f64,
    support: f64,
    vertical: Option<f64>,
    velocity: DVec2,
    last_state: u8,
}

impl Track {
    pub fn new(owner: DVec3, step: &GroundPose) -> Self {
        let at = owner + DVec3::from_array(step.offset.map(f64::from));
        Self {
            root: Root {
                xy: at.truncate(),
                heading: step.yaw,
            },
            height: at.z,
            support: at.z,
            vertical: None,
            velocity: DVec2::ZERO,
            last_state: 0,
        }
    }

    /// Distance still to fall after leaving a ledge. Ordinary smoothing,
    /// swimming and scripted leaps do not put the animal in free fall.
    pub fn descent(&self) -> f32 {
        if self.vertical.is_some() {
            (self.height - self.support).max(0.) as f32
        } else {
            0.
        }
    }

    /// Return a local offset to attach to the player's scene node. The
    /// same world root drives the foot solver, camera and environment.
    pub fn follow(&mut self, owner: DVec3, step: &GroundPose, state: u8, dt: f64) -> DVec3 {
        let target = owner + DVec3::from_array(step.offset.map(f64::from));
        let goal = target.truncate();
        let delta = goal - self.root.xy;
        let action = state >> 5;
        let rush = matches!(action, CHARGE | POUNCE | STRIKE);
        let contact = rush
            && state & 31 <= FLIGHT / 2
            && (action != self.last_state >> 5 || self.last_state & 31 > FLIGHT / 2);

        if delta.length_squared() > 2.8 * 2.8 || (target.z - self.height).abs() > 2.8 {
            // Recall or discontinuous travel. Don't draw a streak across a room.
            *self = Self::new(owner, step);
        } else if dt > 0. {
            let dt = dt.min(0.12);
            let ease = 1. - (-dt * if rush { 33. } else { 17. }).exp();
            let turn = step.yaw - self.root.heading;
            let approach = rush && state & 31 > FLIGHT / 2;
            let rate = (dt * if approach { 15. } else { 9. }) as f32;
            let angle =
                self.root.heading + (turn.sin().atan2(turn.cos()) * ease as f32).clamp(-rate, rate);
            self.root.heading = angle.sin().atan2(angle.cos());
            self.elevate(target.z, dt, ease, contact, step.swimming || rush);

            // Exact step of a critically damped spring. Compensate for
            // its delay with the velocity reported by the room. Keep the
            // displayed position behind the most recent valid sample.
            let (frequency, lead) = if rush { (31., 0.036) } else { (18., 0.069) };
            // The wire speed is unsigned. During a strike the head still
            // points at a closing victim. At heel the animal can side-step
            // while facing forward. Use the short displacement for those
            // steps and the reported heading at a sustained run.
            let speed = f64::from(step.speed);
            let axis = DVec2::from_angle(f64::from(step.yaw));
            let velocity = if approach && axis.dot(delta) < 0. {
                -axis * speed
            } else if !approach && speed <= 1.6 {
                delta.normalize_or_zero() * speed
            } else {
                axis * speed
            };
            let error = -delta - velocity * lead;
            let impulse = (self.velocity + error * frequency) * dt;
            let decay = (-frequency * dt).exp();
            let motion = (error + impulse) * decay - error;
            self.velocity = (self.velocity - impulse * frequency) * decay;
            if contact || motion.dot(delta) >= delta.length_squared() {
                self.root.xy = goal;
                self.velocity = DVec2::ZERO;
            } else {
                self.root.xy += motion;
            }
        }
        self.last_state = state;
        self.root.xy.extend(self.height) - owner
    }

    fn elevate(&mut self, floor: f64, dt: f64, ease: f64, contact: bool, controlled: bool) {
        let step = self.support - floor;
        if controlled {
            self.vertical = None;
        } else if self.vertical.is_none()
            && (0.28..=1.02).contains(&step)
            && self.height - floor > 0.18
        {
            // The path can leave a ramp up to 78 cm above the next
            // support. Launch from the last lip even when smoothing
            // is still bringing the pet up the incline.
            self.height = self.height.max(self.support);
            self.vertical = Some(0.82);
        }
        self.support = floor;
        if let Some(speed) = self.vertical {
            let next = speed - dt * f64::from(game_sim::mobpit::GRAVITY);
            self.height += dt * (speed + next) * 0.5;
            self.vertical = (self.height > floor).then_some(next);
            self.height = self.height.max(floor);
        } else {
            self.height += (floor - self.height) * if contact { 1. } else { ease };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walking(speed: f32) -> GroundPose {
        GroundPose {
            offset: [-0.5, 1., 0.],
            yaw: 0.,
            speed,
            swimming: false,
            guard: 0,
        }
    }

    #[test]
    fn uneven_snapshots_produce_a_steady_stride_through_a_room_boundary() {
        let speed = 4.4;
        let pose = walking(speed);
        let start = DVec3::new(18., -4., 0.);
        for fps in [30, 60, 120] {
            let dt = 1. / f64::from(fps);
            let mut path = Track::new(start, &pose);
            let mut speeds = Vec::new();
            let mut gaps = Vec::new();
            let mut owner = start;
            for frame in 0..fps * 4 {
                // A 20 Hz stream supplies irregular samples at 30 Hz and
                // repeats each position several times at high frame rates.
                let sample = (frame * 20 / fps) as f64 / 20.;
                owner.x = start.x + sample * f64::from(speed);
                let last = path.root.xy.x;
                let offset = path.follow(owner, &pose, 0, dt);
                assert!((path.root.xy.x - owner.x - offset.x).abs() < 1e-8);
                if frame >= fps {
                    speeds.push((path.root.xy.x - last) / dt);
                    gaps.push(-0.5 - offset.x);
                }
            }
            let deviation = (speeds
                .iter()
                .map(|v| (v - f64::from(speed)).powi(2))
                .sum::<f64>()
                / speeds.len() as f64)
                .sqrt();
            assert!(deviation < 0.42, "{fps} Hz: speed rms {deviation:.3} m/s");
            assert!(gaps.iter().all(|&g| (-0.0001..0.31).contains(&g)));
            let goal = owner.x - 0.5;
            for _ in 0..fps {
                let x = path.root.xy.x;
                path.follow(owner, &walking(0.), 0, dt);
                assert!((x..=goal).contains(&path.root.xy.x));
            }
            assert!((path.root.xy.x - goal).abs() < 0.0001);
        }
    }

    #[test]
    fn moving_owner_cannot_pull_a_stationary_pet_off_the_floor() {
        let pose = walking(0.);
        let mut path = Track::new(DVec3::ZERO, &pose);
        let start = path.root.xy;
        for i in 1..=12 {
            let owner = DVec3::new(i as f64, 0., 0.75);
            let pose = GroundPose {
                offset: [-0.5 - i as f32, 1., -0.75],
                ..pose
            };
            let rendered = owner + path.follow(owner, &pose, 0, 1. / 60.);
            assert_eq!(rendered, start.extend(0.));
        }
    }

    #[test]
    fn side_and_back_steps_stay_on_the_path_to_heel() {
        for axis in [DVec2::Y, -DVec2::Y, -DVec2::X] {
            let mut step = walking(1.2);
            let mut path = Track::new(DVec3::ZERO, &step);
            let start = path.root.xy;
            for frame in 1..=9 {
                let target = start + axis * (f64::from(frame) * 0.04);
                step.offset = target.extend(0.).as_vec3().to_array();
                let at = path.follow(DVec3::ZERO, &step, 0, 1. / 30.).truncate() - start;
                assert!(at.perp_dot(axis).abs() < 0.000001);
                assert!(at.dot(axis) > 0. && at.dot(axis) <= (target - start).length() + 1e-6);
                assert_eq!(path.root.heading, 0.);
            }
        }
    }

    #[test]
    fn a_closing_enemy_does_not_pull_the_pet_through_the_target() {
        for fps in [30, 60, 120] {
            let dt = 1. / f64::from(fps);
            let mut step = walking(1.5);
            let mut path = Track::new(DVec3::ZERO, &step);
            for frame in 1..=fps / 2 {
                let tick = frame * 30 / fps;
                step.offset[0] = -0.5 - tick as f32 * 0.05;
                let before = path.root.xy.x;
                let state = (STRIKE << 5) | (FLIGHT - tick as u8);
                let p = path.follow(DVec3::ZERO, &step, state, dt);
                assert!(p.x <= before && p.x >= f64::from(step.offset[0]) - 0.00001);
                assert!(p.x - f64::from(step.offset[0]) < 0.075);
                assert_eq!(path.root.heading, 0.);
            }
        }
    }

    #[test]
    fn stepping_off_a_ledge_follows_one_arc_between_snapshots() {
        let step = walking(4.);
        for fps in [30, 60, 120] {
            let mut path = Track::new(DVec3::Z * 0.68, &step);
            let dt = 1. / f64::from(fps);
            for frame in 1..=fps / 2 {
                let t = f64::from(frame) * dt;
                let owner = DVec3::X * (4. * t);
                let at = path.follow(owner, &step, 0, dt);
                let floor =
                    (0.68 + 0.82 * t - 0.5 * f64::from(game_sim::mobpit::GRAVITY) * t * t).max(0.);
                assert!((at.z - floor).abs() < 1e-6);
                assert!((f64::from(path.descent()) - floor).abs() < 1e-6);
                // A second scene pass at the same timestamp must not
                // advance the arc or launch another one.
                assert_eq!(at, path.follow(owner, &step, 0, 0.));
            }
            assert_eq!(path.descent(), 0.);
        }
    }

    #[test]
    fn small_steps_water_and_scripted_travel_do_not_launch_a_drop() {
        for (drop, swimming, state, x) in [
            (0.18, false, 0, 0.),
            (0.71, true, 0, 0.),
            (0.71, false, POUNCE << 5 | FLIGHT, 0.),
            (0.71, false, STRIKE << 5 | FLIGHT, 0.),
            (0.71, false, CHARGE << 5 | FLIGHT, 0.),
            (0.71, false, 0, 5.),
            (1.62, false, 0, 0.),
        ] {
            let mut step = walking(6.);
            let mut path = Track::new(DVec3::Z * drop, &step);
            step.swimming = swimming;
            let at = path.follow(DVec3::X * x, &step, state, 1. / 30.);
            assert_eq!(path.descent(), 0.);
            assert!(at.z < drop);
        }
    }

    #[test]
    fn impacts_and_recalls_land_at_the_confirmed_position() {
        for action in [CHARGE, POUNCE, STRIKE] {
            let mut pose = walking(12.);
            let owner = DVec3::new(12., 4., 0.75);
            let mut path = Track::new(owner, &pose);
            for clock in (14..=30).rev().step_by(2) {
                pose.offset[0] += 0.8;
                pose.offset[2] += 0.072;
                let local = path.follow(owner, &pose, (action << 5) | clock, 1. / 30.);
                if clock == 14 {
                    assert_eq!(local.to_array(), pose.offset.map(f64::from));
                }
            }
            let next = owner + DVec3::X * 80.;
            let offset = path.follow(next, &pose, 0, 1. / 30.);
            assert_eq!(offset.to_array(), pose.offset.map(f64::from));
        }
    }
}
