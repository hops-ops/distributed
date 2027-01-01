//! Gameplay events drive the presentation. No clip moves the capsule or
//! triggers a hit. A held frame freezes every layer, including recovery.
use crate::locomotion::{bend, smooth, Gait, Leg};
use crate::motion_bank::{Clip, Frame};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion, Vector3};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Quaternion, DVec3 as Vector3};

#[derive(Default)]
pub struct Events {
    pub hp: f64,
    pub shot: u8,
    pub dash: u8,
    pub vz: f64,
    pub air: bool,
    pub dead: bool,
}

#[derive(Clone, Copy)]
pub struct IdleCue {
    pub enabled: bool,
    pub held: bool,
    pub moving: f64,
    pub seconds: f64,
    pub phase: f64,
    pub social: bool,
}

#[derive(Default)]
struct Calm {
    weight: f64,
    seconds: f64,
    phase: f64,
    social: bool,
}

impl Calm {
    fn advance(&mut self, cue: IdleCue, dt: f64) {
        if !cue.enabled {
            *self = Self::default();
            return;
        }
        if cue.held || !dt.is_finite() || dt <= 0. {
            return;
        }
        let target = 1. - smooth(cue.moving / 0.25);
        let rate = if target < self.weight { 18. } else { 2.4 };
        self.weight += (target - self.weight) * (1. - (-dt * rate).exp());
        self.seconds = cue.seconds;
        self.phase = cue.phase;
        self.social = cue.social;
    }

    fn gesture(&self, body: &mut Frame) -> Vector3 {
        let w = self.weight;
        if w < 0.001 {
            return Vector3::ZERO;
        }
        let t = self.seconds;
        let p = self.phase;
        // A stance change arrives gradually, stays for a few breaths, and
        // releases. Each character has a different rhythm and favored side.
        // The asymmetric gestures are little one-shots between quiet rests.
        let pace = 6.4 + 1.3 * p.sin();
        let cycle = (t + p * 1.7) / pace;
        let sign = if cycle.floor().rem_euclid(2.) == 0. {
            1.
        } else {
            -1.
        };
        let age = cycle.fract() * pace;
        let settle = smooth(age / 1.25) * smooth((pace - age) / 1.15);
        let support = sign * settle * w;
        let gesture = smooth((age - 1.35) / 0.48) * smooth((3.35 - age) / 0.72);
        let release = smooth((age - 3.45) / 0.6) * smooth((4.85 - age) / 0.65);
        let breath = (t * (1.65 + 0.16 * p.cos()) + p).sin() * w;
        let glance = if self.social { 0. } else { sign * gesture * w };
        let stretch = if self.social {
            release * w * 0.4
        } else {
            release * w
        };
        let mut turn = |i: usize, x: f64, y: f64, z: f64| {
            body.q[i] = Quaternion::from_rotation_y(y)
                * Quaternion::from_rotation_x(x)
                * Quaternion::from_rotation_z(z)
                * body.q[i];
        };
        // Counterbalance the shift in the spine, distribute a glance over
        // chest and neck, then let one shoulder and wrist settle.
        turn(1, 0.013 * breath, 0.026 * glance, -0.038 * support);
        turn(
            2,
            0.012 * breath - 0.035 * stretch,
            0.033 * glance,
            -0.026 * support,
        );
        turn(3, -0.007 * breath, 0.031 * glance, -0.012 * support);
        turn(4, 0.025 * stretch, 0.105 * glance, 0.018 * support);
        turn(
            5,
            -0.038 * gesture * w + 0.023 * stretch,
            0.18 * glance,
            0.018 * support,
        );
        for (shoulder, arm, elbow, wrist, side) in [(6, 7, 8, 9, -1.), (10, 11, 12, 13, 1.)] {
            let easing = stretch * (0.57 + 0.43 * side * sign);
            turn(
                shoulder,
                -0.075 * easing,
                0.028 * support * side,
                side * 0.045 * easing,
            );
            turn(
                arm,
                0.035 * easing,
                0.,
                side * (0.053 * easing + 0.012 * breath),
            );
            turn(elbow, -0.085 * easing, 0., 0.);
            turn(wrist, -0.055 * easing, 0.042 * easing * side, 0.);
        }
        // Shift the pelvis in metres. Travel solves the feet back to their
        // existing support points, so the change transfers weight naturally.
        Vector3::new(
            0.027 * support,
            -0.009 * settle * w + 0.003 * breath,
            0.006 * support,
        )
    }
}

#[derive(Default)]
pub struct Performance {
    previous: Option<Events>,
    air: f64,
    launch: f64,
    landing: f64,
    death: f64,
    recoil: f64,
    flinch: f64,
    dash: f64,
    combat: f64,
    calm: Calm,
}

impl Performance {
    pub fn idle_advance(&mut self, mut cue: IdleCue, dt: f64) {
        cue.enabled &= self.ground_weight() > 0.98
            && self.combat < 0.01
            && self.landing < 0.01
            && self.dash < 0.01;
        self.calm.advance(cue, dt);
    }

    pub fn idle_gesture(&self, body: &mut Frame) -> Vector3 {
        self.calm.gesture(body)
    }

    pub fn advance(&mut self, event: Events, dt: f64, attack: f64) {
        let prev = self.previous.as_ref().unwrap_or(&event);
        self.recoil = if event.shot > prev.shot {
            1.
        } else {
            (self.recoil - dt / 0.19).max(0.)
        };
        self.flinch = if event.hp < prev.hp && !event.dead {
            1.
        } else {
            (self.flinch - dt / Clip::Hit.duration()).max(0.)
        };
        self.combat = if attack > 0. || self.flinch > 0. || self.recoil > 0. {
            1.
        } else {
            (self.combat - dt / 2.2).max(0.)
        };
        self.dash += (f64::from(event.dash > 0) - self.dash) * (1. - (-dt * 27.).exp());
        self.launch = if event.air {
            if prev.air {
                self.launch + dt
            } else if event.vz > 1. {
                0.
            } else {
                0.3
            }
        } else {
            0.
        };
        self.landing = if event.air {
            0.
        } else if prev.air {
            1.
        } else {
            (self.landing - dt / 0.29).max(0.)
        };
        self.air += (f64::from(event.air) - self.air) * (1. - (-dt * 30.).exp());
        self.death = if event.dead { self.death + dt } else { 0. };
        self.previous = Some(event);
    }

    pub fn active(&self) -> [bool; 3] {
        [self.air > 0.1, self.dash > 0.1, self.recoil > 0.1]
    }

    /// Whether nothing of a fight has happened for a while.
    #[cfg(target_arch = "wasm32")]
    pub fn calm(&self) -> bool {
        self.combat == 0.
    }

    pub fn pain(&self) -> f64 {
        smooth(self.flinch)
    }

    pub fn falling(&self) -> f64 {
        smooth(self.death / 0.13)
    }

    pub fn ground_weight(&self) -> f64 {
        (1. - self.air) * (1. - self.falling())
    }

    /// Start with the fitted grip, shield spacing and body-specific stance
    /// supplied by Vesper. The spine, arms and legs use different masks.
    pub fn compose(
        &self,
        body: &mut Frame,
        gait: &Gait,
        moving: f64,
        clock: f64,
        attack: f64,
        age: f64,
    ) {
        if self.death < 0.13 {
            if moving < 0.999 {
                let idle = Clip::Idle.sample(clock / Clip::Idle.duration());
                let blend = (1. - moving) * (1. - attack);
                let relaxed = blend
                    * self.ground_weight()
                    * (1. - smooth(self.combat / 0.32))
                    * (1. - smooth(self.landing));
                // The source idle keeps both knees flexed for a strike.
                // Return towards standing height when clear of combat.
                for start in [14, 18] {
                    for joint in &mut body.q[start..start + 3] {
                        *joint = joint.slerp(Quaternion::IDENTITY, relaxed * 0.705);
                    }
                }
                body.hips.y += 0.014 * relaxed;
                body.hips.x *= 1. - 0.45 * relaxed;
                for i in 1..14 {
                    let weight = if i < 6 { 0.75 - 0.52 * relaxed } else { 0.2 };
                    body.q[i] = body.q[i].slerp(idle.q[i], blend * weight);
                }
                body.q[1] = Quaternion::from_rotation_x(-0.046 * relaxed) * body.q[1];
                body.q[4] = Quaternion::from_rotation_x(-0.047 * relaxed) * body.q[4];
                body.q[5] = Quaternion::from_rotation_x(0.068 * relaxed) * body.q[5];
                body.hips.x += idle.hips.x * blend * 0.5;
            }
            if moving > 0.001 {
                let stride = Clip::stride(gait.phase, gait.direction, gait.run, gait.fast);
                for i in 0..22 {
                    let mask = match i {
                        0 => 0.68,
                        1..=5 => 0.75,
                        6..=9 => 0.19,
                        10..=13 => 0.34,
                        _ => 1.,
                    };
                    let under_attack = if i < 14 { 1. - attack } else { 1. };
                    body.q[i] = body.q[i].slerp(stride.q[i], moving * mask * under_attack);
                }
                body.hips.x += stride.hips.x.clamp(-0.05, 0.05) * 0.30 * moving;
                body.q[1] = Quaternion::from_rotation_x(
                    (0.025 * gait.run + 0.11 * self.dash) * (1. - attack),
                ) * body.q[1];
            }

            let guard = smooth(self.combat / 0.32) * (1. - attack) * (1. - moving * 0.65);
            if guard > 0.001 {
                let stance = Clip::Guard.sample(clock / Clip::Guard.duration());
                for i in 1..14 {
                    body.q[i] =
                        body.q[i].slerp(stance.q[i], guard * if i < 6 { 0.6 } else { 0.86 });
                }
            }

            if self.air > 0.001 || self.landing > 0. {
                let mut air = Clip::Air.sample(clock / Clip::Air.duration());
                if self.launch < 0.21 && self.landing == 0. {
                    air.blend(
                        &Clip::Takeoff.sample(0.45 + self.launch * 2.9),
                        1. - smooth((self.launch - 0.09) / 0.12),
                    );
                }
                let land = smooth(self.landing);
                if land > 0. {
                    air.blend(&Clip::Land.sample(1. - self.landing), 1. - self.air);
                }
                let weight = self.air + (1. - self.air) * land;
                for i in 0..22 {
                    let mask = match i {
                        0..=5 => 0.65 * (1. - attack),
                        6..=13 => 0.38 * (1. - attack),
                        _ => 1.,
                    };
                    body.q[i] = body.q[i].slerp(air.q[i], mask * weight);
                }
                // Vertical travel already comes from simulation.
                body.hips.y += (air.hips.y.clamp(-0.18, 0.05) + 0.02) * weight;
            }

            if attack > 0. {
                let mut slash = Clip::Strike.sample(age / 0.205);
                if age > 0.175 {
                    slash.blend(
                        &Clip::Recover.sample((age - 0.175) / 0.225),
                        smooth((age - 0.175) / 0.055),
                    );
                }
                for i in 0..14 {
                    let weight = match i {
                        0 => 0.16,
                        1..=5 => 0.65,
                        6..=9 => 0.92,
                        _ => 0.30,
                    };
                    body.q[i] = body.q[i].slerp(slash.q[i], attack * weight);
                }
            }
        }
        if self.death > 0. {
            body.blend(
                &Clip::Death.sample(self.death / Clip::Death.duration()),
                self.falling(),
            );
        }
    }

    /// Apply reactions after the combat stance has posed the upper body.
    pub fn react(&self, body: &mut Frame) {
        if self.death == 0. {
            if self.flinch > 0. {
                let hit = Clip::Hit.sample(1. - self.flinch);
                let rest = Clip::Hit.sample(0.8);
                for i in 1..14 {
                    let delta = hit.q[i] * rest.q[i].inverse();
                    body.q[i] = Quaternion::IDENTITY.slerp(delta, self.pain() * 0.66) * body.q[i];
                }
            }
            body.q[2] = Quaternion::from_rotation_x(-0.15 * self.recoil.powi(2)) * body.q[2];
        }
    }
}

/// Move the pelvis over a fixed ankle while retaining the existing bend
/// plane and axial twist. The ankle's orientation (and hence the toe) is
/// held, including an authored foot pitch during an idle transition.
pub fn keep_support(body: &mut Frame, before: &Frame, start: usize, leg: &Leg, shift: Vector3) {
    let pelvis = before.q[0];
    let thigh = pelvis * before.q[start];
    let shin = thigh * before.q[start + 1];
    let foot = shin * before.q[start + 2];
    let upper = thigh * leg.thigh;
    let lower = shin * leg.shin;
    let (a, b) = bend(upper.length(), lower.length(), upper + lower - shift, upper);
    let turned_thigh = Quaternion::from_rotation_arc(upper.normalize(), a) * thigh;
    let turned_shin = Quaternion::from_rotation_arc(lower.normalize(), b) * shin;
    body.q[start] = pelvis.inverse() * turned_thigh;
    body.q[start + 1] = turned_thigh.inverse() * turned_shin;
    body.q[start + 2] = turned_shin.inverse() * foot;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locomotion::{Motion, Sample};

    fn event() -> Events {
        Events {
            hp: 100.,
            ..Default::default()
        }
    }

    #[test]
    fn action_edges_and_landing_blend_back_to_the_same_stride() {
        let mut player = Performance::default();
        let mut motion = Motion::default();
        let dt = 1. / 60.;
        for frame in 0..180 {
            let air = (40..82).contains(&frame);
            let slash = (8..20).contains(&frame);
            let dash = (24..36).contains(&frame);
            let speed = if dash { 14. } else { 5. };
            let event = Events {
                hp: if frame < 96 { 100. } else { 75. },
                air,
                vz: if air {
                    8.5 - (frame - 40) as f64 * 0.4
                } else {
                    0.
                },
                dash: u8::from(dash),
                shot: u8::from((7..18).contains(&frame)),
                dead: false,
            };
            motion.advance(
                Sample {
                    distance: speed * dt,
                    velocity: [0., speed],
                    face: 0.,
                    held: false,
                    grounded: !air,
                    attacking: slash,
                    strike: frame == 8,
                    replica: true,
                },
                dt,
                0.82,
            );
            let (attack, _) = motion.slash();
            player.advance(event, dt, attack);
            let gait = motion.gait(0.82);
            let mut body = Clip::Idle.sample(0.);
            player.compose(
                &mut body,
                &gait,
                motion.moving,
                dt * frame as f64,
                attack,
                motion.attack_time.unwrap_or(0.),
            );
            player.react(&mut body);
            assert!(body.hips.is_finite() && body.q.iter().all(|q| q.is_normalized()));
            match frame {
                11 => assert!(player.active()[2] && attack > 0.5),
                34 => assert!(player.dash > 0.9),
                65 => assert!(player.ground_weight() < 0.01),
                83 => assert!(player.landing > 0.9),
                96 => assert_eq!(player.pain(), 1.),
                150 => assert!(player.ground_weight() > 0.99 && player.pain() == 0.),
                _ => {}
            }
        }
    }

    #[test]
    fn shifting_weight_keeps_the_soles_on_their_authored_support() {
        for name in ["kael", "lyra"] {
            let (_, rest, legs) = crate::rig_fixture::player(name);
            for (start, leg) in [14, 18].into_iter().zip(legs) {
                let before = Clip::Idle.sample(0.35);
                let shift = Vector3::new(0.022, -0.014, 0.005);
                let mut supported = before;
                keep_support(&mut supported, &before, start, &leg, shift);
                let ankle = |pose: Frame, hips: Vector3| {
                    let thigh = pose.q[0] * pose.q[start];
                    let shin = thigh * pose.q[start + 1];
                    (
                        hips + pose.q[0] * leg.socket + thigh * leg.thigh + shin * leg.shin,
                        shin * pose.q[start + 2],
                    )
                };
                let (origin, foot) = ankle(before, rest);
                let (moved, same_foot) = ankle(supported, rest + shift);
                assert!(
                    origin.distance(moved) < 0.0015,
                    "{name}: {origin:?} -> {moved:?}"
                );
                assert!(foot.angle_between(same_foot) < 1e-6);
            }
        }
    }

    #[test]
    fn calm_gestures_shift_support_look_around_and_yield_to_gameplay() {
        let mut player = Performance::default();
        let dt = 1. / 60.;
        let mut cue = IdleCue {
            enabled: true,
            held: false,
            moving: 0.,
            seconds: 0.,
            phase: 0.4,
            social: false,
        };
        let base = Clip::Idle.sample(0.);
        let mut range = [0_f64, 0_f64];
        let mut glance = 0_f64;
        for i in 0..900 {
            cue.seconds = dt * f64::from(i);
            player.idle_advance(cue, dt);
            let mut posed = base;
            let pelvis = player.idle_gesture(&mut posed);
            range[0] = range[0].min(pelvis.x);
            range[1] = range[1].max(pelvis.x);
            glance = glance.max(posed.q[5].angle_between(base.q[5]));
            assert!(posed.q.iter().all(|q| q.is_normalized()));
            assert!(pelvis.length() < 0.035);
        }
        assert!(range[0] < -0.02 && range[1] > 0.02);
        assert!(glance > 0.15 && glance < 0.25);
        let mut posed = base;
        let held = player.idle_gesture(&mut posed);
        cue.held = true;
        cue.seconds += 10.;
        player.idle_advance(cue, dt);
        let mut frozen = base;
        assert_eq!(player.idle_gesture(&mut frozen), held);
        assert_eq!(frozen.q, posed.q);
        cue.held = false;
        player.advance(event(), dt, 1.);
        player.idle_advance(cue, dt);
        let mut combat = base;
        assert_eq!(player.idle_gesture(&mut combat), Vector3::ZERO);
        assert_eq!(combat.q, base.q);
        cue.enabled = false;
        player.idle_advance(cue, dt);
        assert_eq!(player.idle_gesture(&mut combat), Vector3::ZERO);
    }

    #[test]
    fn lethal_hit_plays_once_and_respawn_releases_the_pose() {
        let mut p = Performance::default();
        p.advance(event(), 0.02, 0.);
        for _ in 0..100 {
            p.advance(
                Events {
                    hp: 0.,
                    dead: true,
                    ..event()
                },
                0.02,
                0.,
            );
        }
        let mut body = Clip::Idle.sample(0.);
        p.compose(&mut body, &Motion::default().gait(0.86), 0., 0., 0., 0.);
        assert!(body.hips.y < -0.5);
        assert_eq!(p.ground_weight(), 0.);
        p.advance(event(), 0.02, 0.);
        assert_eq!(p.ground_weight(), 1.);
    }
}
