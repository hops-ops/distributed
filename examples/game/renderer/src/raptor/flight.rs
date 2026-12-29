//! The room owns targets and damage. Sample its one-second attack in
//! continuous world coordinates so moving the owner cannot drag an impact
//! along behind them. Return only the pose relative to the current owner.
use super::{head::Head, talons};
use crate::{companion_clock::Clock, greeting::Greeting};
use game_sim::mobpit::companion::{greeting, MEND, OWL, STOOP, STRIKE};
use glam::{DQuat, DVec3};
use std::f64::consts::{PI, TAU};

mod landing;
use landing::Landing;

pub(super) type Uniforms = [[f32; 4]; 8];

pub(crate) struct Frame {
    pub owner: DVec3,
    pub face: f64,
    pub speed: f64,
    pub still: bool,
    /// In the owner's local frame, after the player's animation.
    pub socket: Option<(DVec3, f64)>,
    pub state: u8,
    pub target: u32,
    pub level: u16,
    pub portrait: bool,
    pub reduced: bool,
    pub dt: f64,
}

pub(crate) struct Pose {
    pub position: DVec3,
    pub rotation: DQuat,
    pub uniforms: Uniforms,
    /// Confirmed point of impact and heading of the approach.
    pub contact: Option<(DVec3, f64)>,
    /// Keep the rhythmic body bob out of close-up camera movement.
    pub bob: f64,
}

pub(crate) struct Flight {
    owl: bool,
    age: f64,
    phase: f64,
    yaw: f64,
    course: f64,
    cruise: f64,
    roll: f64,
    landing: Landing,
    clock: Clock,
    greeting: Greeting,
    owner: Option<DVec3>,
    last: DVec3,
    velocity: DVec3,
    dive: Option<Dive>,
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn wrap(a: f64) -> f64 {
    a.sin().atan2(a.cos())
}
fn forward(yaw: f64) -> DVec3 {
    DVec3::new(yaw.cos(), 0., -yaw.sin())
}
fn right(yaw: f64) -> DVec3 {
    DVec3::new(yaw.sin(), 0., yaw.cos())
}
fn heading(d: DVec3) -> f64 {
    (-d.z).atan2(d.x)
}
fn gain(rate: f64, dt: f64) -> f64 {
    1. - (-rate * dt).exp()
}

/// For a full attack and a cancelled one, keep the launch, impact,
/// and turn in world space. Only the end of the return follows the owner.
struct Dive {
    action: u8,
    start: DVec3,
    aim: DVec3,
    phase: f64,
    side: f64,
    direction: f64,
    launch: f64,
    extension: f64,
    exit: Option<DVec3>,
    release: Option<f64>,
}

impl Dive {
    fn new(action: u8, start: DVec3, aim: DVec3, yaw: f64, launch: f64) -> Self {
        let d = aim - start;
        let direction = if d.x.hypot(d.z) > 0.16 {
            heading(d)
        } else {
            yaw
        };
        let side = if wrap(yaw - direction) < 0. { -1. } else { 1. };
        Self {
            action,
            start,
            aim,
            phase: 0.,
            side,
            direction,
            launch,
            extension: 0.,
            exit: None,
            release: None,
        }
    }

    fn track(&mut self, aim: DVec3, owner: DVec3, t: f64, dt: f64) {
        self.phase = t;
        if self.exit.is_some() || t > 0.5 {
            return;
        }
        // Quantization in the wire offset is 10 cm. Ease through the
        // steps but honor the final room sample on the contact frame.
        self.aim = self.aim.lerp(aim, gain(18., dt).max(smooth(0.405, 0.5, t)));
        // Over a nearby target the feet drop straight down. On a long
        // pass they swing out in front, ahead of the breast.
        let reach = self.aim - owner;
        self.extension = smooth(0.62, 1.19, reach.x.hypot(reach.z));
        let d = self.aim - self.start;
        if d.x.hypot(d.z) > 0.16 {
            self.direction += wrap(heading(d) - self.direction) * gain(21., dt);
        }
    }

    fn rejoin(&mut self, last: DVec3, yaw: f64, dt: f64) {
        if self.exit.is_none() {
            // Target died or left reach. Peel away where we actually
            // were. A cast can also replace the automatic attack.
            self.release = Some(self.phase);
            self.exit = Some(last);
            self.phase = 0.5;
            self.direction = yaw;
            self.action = 0;
        } else {
            self.phase += dt;
        }
    }

    fn bearing(&self, home: DVec3) -> f64 {
        let toward = heading(home - self.exit.unwrap_or(self.aim));
        let turn =
            self.side * PI + wrap(toward - self.direction - self.side * PI).clamp(-0.86, 0.86);
        self.direction + turn * smooth(0.456, 0.663, self.phase)
    }

    fn path(&mut self, contact: DVec3, home: DVec3, owner: DVec3, reduced: bool) -> DVec3 {
        // Two Hermite arcs share a tangent at the target. Rise off
        // the pad before extending the inner wing over the player.
        let rise = if self.action == STOOP { 0.78 } else { 0.36 };
        let strength = if reduced { 0.22 } else { 1. };
        let outbound = self.phase < 0.5;
        let hit = if outbound {
            contact
        } else {
            *self.exit.get_or_insert(contact)
        };
        let depth = (hit - self.start).length();
        let momentum = forward(self.direction) * (0.65 * depth).clamp(0.55, 4.1);
        let wing = right(self.direction) * self.side * strength;
        let (point, station, progress) = if outbound {
            let delay = 0.061 * self.launch;
            let s = ((self.phase - delay) / (0.5 - delay)).max(0.);
            let lift = self.launch * smooth(0., 0.125, self.phase) * 0.69;
            let point = (self.start + DVec3::Y * lift).lerp(hit, smooth(0., 1., s));
            (
                point
                    + momentum * (s * s * (s - 1.) * (1. - 2. * delay))
                    + (DVec3::Y * (rise * strength) - wing * 0.11) * arch(s),
                self.start,
                1. - s,
            )
        } else {
            let s = (2. * self.phase - 1.).min(1.);
            // Carry speed past the target, then finish the bank before
            // accelerating back toward the player.
            let u = s - 0.61 * s * (1. - s).powi(3);
            let radius = 0.28 + 0.16 * depth.min(8.);
            (
                hit.lerp(home, smooth(0., 1., u))
                    + momentum * (s * (1. - s).powi(2))
                    + (DVec3::Y * (0.74 * rise * strength) - wing * (radius * (1.5 - s))) * arch(s),
                home,
                s,
            )
        };
        // Flights to the far side of the player need room for the
        // downstroke. Round the crossing over the player.
        let a = (hit - owner).with_y(0.);
        let b = (station - owner).with_y(0.);
        let d = b - a;
        // Bias toward the midpoint on very short passes, where tiny
        // changes to the target would flip the closest point end to end.
        let nearest = ((0.145 - a.dot(d)) / (0.29 + d.length_squared())).clamp(0., 1.);
        let gap = (a + nearest * d).length();
        let crossing = smooth(1.39, 0.45, gap);
        let above = 0.25 + 0.53 * nearest;
        let lift = smooth(0., above, progress) * smooth(1., above, progress);
        let height = if outbound {
            1.16 - (0.52 + 0.31 * strength) * self.launch
        } else {
            1.16
        };
        let close = smooth(1.36, 0.72, a.length());
        let outside = if outbound { 0.94 } else { 0.41 };
        let at = point
            + DVec3::Y * (height * crossing * lift)
            + a * (outside * close * arch((progress * 1.78).min(1.)));
        // Leave headroom even when the player walks under the turn.
        let delta = at - owner;
        let overhead = smooth(1., 0.36, delta.x.hypot(delta.z))
            * smooth(0., 0.276, progress)
            * smooth(1., 0.69, progress);
        at + DVec3::Y * ((2.38 - delta.y).max(0.) * overhead)
    }
}

fn arch(s: f64) -> f64 {
    16. * s * s * (1. - s) * (1. - s)
}

struct Beat {
    action: u8,
    t: f64,
    arc: f64,
    dive: bool,
    mend: f64,
    strike: f64,
    hit: f64,
    reach: f64,
    tilt: f64,
}

impl Beat {
    fn new(action: u8, t: f64, previous: Option<&Dive>) -> Self {
        let arc = if action == 0 {
            0.
        } else {
            (t * PI).sin().powi(2)
        };
        let dive = matches!(action, STRIKE | STOOP);
        // When an action is interrupted, drop the attack glow at
        // once, but release the wings and talons over the next 180 ms.
        let (pose, weight) = match previous {
            _ if dive => (t, 1.),
            Some(path) if path.exit.is_none() => (path.phase, 1.),
            Some(Dive {
                release: Some(when),
                phase,
                ..
            }) => (*when, smooth(0.68, 0.5, *phase)),
            _ => (0., 0.),
        };
        let window = |a, b, c, d| smooth(a, b, pose) * smooth(d, c, pose) * weight;
        let hit = window(0.33, 0.486, 0.509, 0.655);
        Self {
            action,
            t,
            arc,
            dive,
            mend: if action == MEND { arc } else { 0. },
            strike: (pose * PI).sin().powi(2) * weight,
            tilt: -0.546 * (TAU * pose).sin() * weight + 0.164 * hit,
            hit,
            reach: window(0.18, 0.477, 0.538, 0.72),
        }
    }
}

struct Formation {
    home: DVec3,
    pad_yaw: f64,
    idle: f64,
    turn: f64,
    bob: f64,
    effort: f64,
    strength: f64,
    folded: f64,
    s: f64,
    c: f64,
}

impl Flight {
    pub fn new(kind: u8, face: f64, seed: u8) -> Self {
        let start = f64::from(seed) * 0.11;
        Self {
            owl: kind == OWL,
            age: start,
            phase: start,
            yaw: face,
            course: face,
            cruise: 0.,
            roll: 0.,
            landing: Landing::default(),
            clock: Clock::default(),
            greeting: Greeting::default(),
            owner: None,
            last: DVec3::ZERO,
            velocity: DVec3::ZERO,
            dive: None,
        }
    }

    pub fn perched(&self) -> f64 {
        self.landing.folded()
    }

    pub fn sample(&mut self, f: Frame, indoors: impl Fn(DVec3) -> bool) -> Pose {
        let dt = f.dt.clamp(0., 0.12);
        let travel = self.owner.is_none_or(|old| old.distance(f.owner) > 4.);
        self.owner = Some(f.owner);
        if travel {
            self.course = f.face;
            self.yaw = f.face;
            self.roll = 0.;
            self.landing.rebase();
            self.dive = None;
            self.cruise = (f.speed / 5.).min(1.);
            self.clock = Clock::default();
            self.greeting = Greeting::default();
        }
        self.greeting.advance(greeting(u32::from(f.state)), dt);
        let t = f64::from(self.clock.advance(f.state, dt as f32));
        let beat = Beat::new(f.state >> 5, t, self.dive.as_ref());
        let launch = self.perched();
        let air = self.formation(&f, &beat, dt, indoors);
        if travel {
            self.last = air.home;
            self.velocity = DVec3::ZERO;
        }
        self.aim(&f, &beat, launch, dt);
        let pitch = self.pitch(&air, &beat);
        let rotation = self.steer(&air, pitch, dt);
        let extension = self.dive.as_ref().map_or(0., |path| path.extension);
        let leg = (-1.25 + (1.33 + 0.90 * extension) * beat.reach) * (1. - air.folded);

        let at = if let Some(path) = &mut self.dive {
            let contact = path.aim - rotation * talons::contact(leg) * talons::SCALE;
            path.path(contact, air.home, f.owner, f.reduced)
        } else {
            air.home
        };
        if dt > 1e-5 {
            self.velocity = (at - self.last) / dt;
        }
        self.last = at;
        let uniforms = self.uniforms(&f, &beat, &air, pitch, leg);
        Pose {
            position: self.last - f.owner,
            contact: self
                .dive
                .as_ref()
                .filter(|path| beat.dive && path.phase >= 0.5)
                .map(|path| (path.aim - f.owner, path.direction)),
            rotation,
            uniforms,
            bob: air.bob * (1. - beat.strike),
        }
    }

    fn aim(&mut self, f: &Frame, b: &Beat, launch: f64, dt: f64) {
        if b.dive {
            let [x, y, z, _] = f.target.to_le_bytes();
            let at = f.owner + DVec3::new(x as i8 as f64, z as i8 as f64, -(y as i8 as f64)) * 0.1;
            if self
                .dive
                .as_ref()
                .is_none_or(|d| d.action != b.action || b.t < d.phase)
            {
                self.dive = Some(Dive::new(b.action, self.last, at, self.yaw, launch));
            }
            if let Some(path) = &mut self.dive {
                path.track(at, f.owner, b.t, dt);
            }
        } else if let Some(path) = &mut self.dive {
            path.rejoin(self.last, self.yaw, dt);
            if path.phase >= 1. {
                self.dive = None;
            }
        }
    }

    fn formation(
        &mut self,
        f: &Frame,
        b: &Beat,
        dt: f64,
        indoors: impl Fn(DVec3) -> bool,
    ) -> Formation {
        let strength = if f.reduced { 0.18 } else { 1. };
        let Beat { mend, strike, .. } = *b;
        self.age += dt;
        let speed = (f.speed / 5.).min(1.);
        self.cruise += (speed - self.cruise) * gain(6.6, dt);
        let cruise = self.cruise;
        let beat = if self.owl { 2.98 } else { 3.42 };
        self.phase = (self.phase + dt * TAU * (beat - 0.78 * cruise)) % TAU;
        let (s, c) = self.phase.sin_cos();
        let turn = wrap(f.face - self.course);
        self.course += (turn * gain(6.4, dt)).clamp(-4.55 * dt, 4.55 * dt);
        let front = forward(self.course);
        let across = right(self.course);
        // Keep the orbit off the weapon arm and turn around the player,
        // never straight through the player's head on a reversal.
        let drift = (self.age * 1.23).sin() * strength;
        let sway = (self.age * 0.73).sin() * strength * (1. - cruise);
        let station = across * (1.29 + 0.13 * drift)
            + front * (-0.19 - 0.59 * cruise + 0.57 * sway)
            + DVec3::Y * (1.84 + 0.074 * strength * (self.age * 1.99).sin());
        let housed = indoors(DVec3::ZERO) || indoors(station);
        self.landing.advance(f, b, housed, dt);
        let folded = self.perched();
        let (path, pad_yaw) = self.landing.path(f, station, &mut self.course, dt);
        let glide =
            cruise * ((self.age * 2.1).sin() + 0.34 * (self.age * 3.13).cos() + 0.47).clamp(0., 1.);
        let effort = strength
            * (1. - 0.37 * cruise)
            * (1. - 0.91 * glide)
            * (1. - 0.76 * strike)
            * (1. - folded);
        let bob = -0.017 * s * effort;
        let perch_lift = 0.208 * strength * (PI * folded).sin();
        let home = f.owner + path + DVec3::Y * (bob + perch_lift);
        let idle = self.course + 0.413 * sway;
        let drift = (DVec3::Y * 0.31 - across * 0.39) * mend * strength;
        Formation {
            home: home + drift,
            pad_yaw,
            idle: idle + wrap(heading(-station) - idle) * mend,
            turn,
            bob,
            effort,
            strength,
            folded,
            s,
            c,
        }
    }

    fn steer(&mut self, air: &Formation, pitch: f64, dt: f64) -> DQuat {
        let Formation {
            idle,
            home,
            folded,
            pad_yaw,
            turn,
            strength,
            ..
        } = *air;
        let target = if let Some(path) = &self.dive {
            let turn = path.bearing(home);
            // On short passes the player can overtake the bird. As it
            // leaves the bank, steer along the actual return path.
            let speed = self.velocity.x.hypot(self.velocity.z);
            let course = smooth(0.556, 0.69, path.phase) * smooth(1.1, 4.3, speed);
            let look = turn + wrap(heading(self.velocity) - turn) * course;
            look + wrap(idle - look) * smooth(0.93, 1., path.phase)
        } else {
            idle
        };
        let target = target + wrap(pad_yaw - target) * folded;
        let delta = wrap(target - self.yaw);
        let (limit, speed) = if self.dive.is_some() {
            (16.6, 39.)
        } else {
            (5.75, 7.4)
        };
        let step = delta * gain(speed, dt);
        self.yaw = wrap(self.yaw + step.clamp(-limit * dt, limit * dt));
        // Match the socket exactly once the toes are bearing weight.
        if folded >= 0.96 {
            self.yaw = pad_yaw;
        } else if folded > 0.4 {
            let align = 1. - (1. - smooth(0.4, 0.96, folded)).powf(30. * dt);
            self.yaw = wrap(self.yaw + wrap(pad_yaw - self.yaw) * align);
        }
        let bank = (delta * 0.45 + 0.19 * turn).clamp(-0.63, 0.63) * (1. - folded) * strength;
        self.roll += (bank - self.roll) * gain(9.2, dt);
        let roll = self.roll * (1. - folded);
        DQuat::from_rotation_y(self.yaw)
            * DQuat::from_rotation_z(pitch)
            * DQuat::from_rotation_x(roll)
    }

    fn pitch(&self, air: &Formation, b: &Beat) -> f64 {
        let Formation {
            folded,
            c,
            effort,
            strength,
            ..
        } = *air;
        let pitch =
            0.146 * (1. - self.cruise) + 0.038 * c * effort + 0.14 * b.mend + b.tilt * strength;
        pitch + (talons::PITCH - pitch) * folded
    }

    /// Positive is a full blink. On quick head turns a translucent
    /// third lid sweeps out from the bill instead, using the negative
    /// half of the same channel. Strike and mend quiet the glance.
    fn watch(&self, strength: f64) -> (f64, f64) {
        let (a, da) = (self.age * 1.39).sin_cos();
        let (db, b) = (self.age * 2.42).sin_cos();
        let scan = a + 0.56 * b;
        let glance = (2.1 * scan).tanh() * strength;
        let interval = if self.owl { 4.77 } else { 3.62 };
        let phase = self.age % interval;
        let blink = smooth(0.114, 0.017, (phase - 0.14).abs());
        let speed = (1.39 * da - 0.56 * 2.42 * db).abs();
        let turning = smooth(1., 1.83, speed * strength);
        let duration = if self.owl { 0.129 } else { 0.082 };
        let clear = smooth(0.26, 0.42, phase) * smooth(interval, interval - 0.19, phase);
        let film = turning * clear * smooth(duration, 0.012, scan.abs() / speed.max(0.1));
        (glance, blink - film)
    }

    fn uniforms(&self, f: &Frame, b: &Beat, air: &Formation, pitch: f64, leg: f64) -> Uniforms {
        let Formation {
            folded,
            c,
            s,
            effort,
            strength,
            ..
        } = *air;
        let Beat {
            action,
            mend,
            hit,
            strike,
            t,
            arc,
            reach,
            ..
        } = *b;
        let cruise = self.cruise;
        let mut pose = Uniforms::default();
        let flare = hit * strength;
        pose[0] = [
            0.14 + 0.82 * s * effort + 0.17 * flare,
            -0.49 * c * effort - 0.12 + 0.19 * flare,
            0.15 * c.max(0.) * effort + 0.57 * strike - 0.41 * flare,
            -0.38 * c * effort,
        ]
        .map(|v| v as f32);
        let (glance, lid) =
            self.watch((1. - 0.72 * cruise) * strength * (1. - strike.sqrt()) * (1. - mend));
        let gaze = if self.owl { 1.03 } else { 0.48 };
        // Face the keeper once both feet are on the shoulder. The owl
        // cocks its head, the hawk dips its bill and blinks more quickly.
        let greet = self.greeting.envelope(0.205, 0.381, 0.204) * smooth(0.67, 1., folded);
        let nod = self.greeting.nod(if self.owl { 0.163 } else { 0.109 });
        let answer = nod * strength;
        let bow = if self.owl {
            0.476 + 0.074 * answer
        } else {
            0.425 + 0.163 * answer
        };
        let cant = if self.owl {
            0.055 + 0.284 * answer
        } else {
            0.035 * answer
        };
        let turn = if self.owl { -1.47 } else { -1.26 };
        // An idle greeting must preserve the signed third-lid sweep.
        let blink = greet * smooth(if self.owl { 0.6 } else { 0.836 }, 1., nod);
        let lid = lid.max(blink) + lid.min(0.) * (1. - greet);
        // Reach from the base of the neck before dipping the bill.
        // Rotating around the skull alone buries the hook in the ruff.
        let extend = if self.owl { 0.061 } else { 0.042 } + 0.009 * answer;
        pose[6] = [bow, cant, extend, 0.011].map(|v| (greet * v) as f32);
        // The hawk's short chirp and the owl's rounder hoot follow the
        // nod. The throat settles a fraction after the beak closes.
        let (gape, throat) = if self.owl {
            (
                0.133 * self.greeting.pulse(2.13, 2.34, 2.53, 2.77),
                self.greeting.pulse(2.04, 2.33, 2.56, 2.89),
            )
        } else {
            (
                0.226 * self.greeting.pulse(2.01, 2.136, 2.25, 2.4),
                self.greeting.pulse(1.93, 2.104, 2.27, 2.53),
            )
        };
        let [x, y] = Head::new(self.owl).hinge();
        pose[7] = [(greet * gape) as f32, (greet * throat) as f32, x, y];
        let fan =
            (0.69 - 0.23 * cruise + 0.31 * hit + 0.27 * mend) * (1. - folded) + 0.245 * folded;
        pose[1] = [
            0.115 + 0.102 * c * effort - 0.19 * hit,
            fan,
            leg,
            gaze * glance * (1. - greet) + turn * greet,
        ]
        .map(|v| v as f32);
        let glow = match action {
            STOOP => [1., 0.31, 0.038],
            MEND => [0.08, 0.94, 0.73],
            _ => [0.; 3],
        };
        pose[2] = [
            glow[0] * arc as f32,
            glow[1] * arc as f32,
            glow[2] * arc as f32,
            t as f32,
        ];
        pose[3] = [
            pitch as f32,
            f32::from(self.owl),
            folded as f32,
            f32::from(f.level),
        ];
        // In a tight pass, draw the wrists in without folding the legs.
        let rel = self.last - f.owner;
        let tuck = if self.dive.is_some() {
            0.70 * smooth(1.19, 0.58, rel.x.hypot(rel.z)) * smooth(2.53, 1.91, rel.y)
        } else {
            0.
        };
        pose[4] = [
            (lid * (1. - strike.sqrt())) as f32,
            f32::from(f.portrait),
            ((1. - folded) * (1. - reach)) as f32,
            tuck as f32,
        ];
        let [gx, gy, gz] = talons::GRIP;
        pose[5] = [gx, gy, gz, talons::PITCH as f32];
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::companion::{FLIGHT, HAWK};

    fn frame(state: u8, dt: f64) -> Frame {
        Frame {
            owner: DVec3::ZERO,
            face: 0.,
            speed: 0.,
            still: true,
            socket: Some((DVec3::new(-0.052, 1.47, 0.194), 0.)),
            state,
            target: 0,
            level: 2,
            portrait: true,
            reduced: false,
            dt,
        }
    }

    fn sweep(action: u8, remaining: u8, dt: f64) -> Frame {
        let mut f = frame((action << 5) | remaining, dt);
        f.target = u32::from_le_bytes([70, 249, 7, 0]);
        f
    }

    fn talons_at(pose: &Pose) -> DVec3 {
        let swing = f64::from(pose.uniforms[1][2]);
        pose.position + pose.rotation * talons::contact(swing) * talons::SCALE
    }

    #[test]
    fn quick_turns_use_the_third_lid_but_reduced_motion_keeps_a_normal_blink() {
        let mut sweep = [0; 2];
        for (i, kind) in [HAWK, OWL].into_iter().enumerate() {
            let mut flight = Flight::new(kind, 0., 0);
            let mut reduced = Flight::new(kind, 0., 0);
            let mut shut = 0;
            for _ in 0..3600 {
                let mut f = frame(0, 1. / 120.);
                let full = flight.sample(frame(0, f.dt), |_| false).uniforms[4][0];
                f.reduced = true;
                let quiet = reduced.sample(f, |_| false).uniforms[4][0];
                assert!((-1.0..=1.0).contains(&full));
                assert_eq!(quiet, full.max(0.));
                if full < -0.5 {
                    sweep[i] += 1;
                }
                if full > 0.9 {
                    shut += 1;
                }
            }
            assert!(shut > 0 && sweep[i] > 0);
        }
        assert!(sweep[1] > sweep[0]);
    }

    #[test]
    fn stride_across_a_room_edge_and_hit_on_a_repeated_or_skipped_stamp() {
        for (kind, action) in [(HAWK, STOOP), (HAWK, STRIKE), (OWL, STRIKE)] {
            for fps in [30, 60, 120] {
                let dt = 1. / f64::from(fps);
                let mut flight = Flight::new(kind, 0., 111);
                let mut prev = 0.;
                let mut gap = 10.;
                let mut peaks = 0_f64;
                let mut last = None;
                for i in 0..fps {
                    let tick = i * 30 / fps;
                    let stamp = (tick / 3 * 3) as u8;
                    let mut f = sweep(action, FLIGHT - stamp, dt);
                    f.owner.x = 19.5 + 2. * f64::from(i) * dt;
                    f.speed = 2.;
                    f.still = false;
                    let owner = f.owner;
                    let pose = flight.sample(f, |_| false);
                    let t = pose.uniforms[2][3];
                    assert!(t >= prev);
                    if tick < 15 {
                        assert!(t < 0.5 && pose.contact.is_none());
                    }
                    if i == fps / 2 {
                        assert_eq!(t, 0.5);
                        gap = talons_at(&pose).distance(DVec3::new(7., 0.7, 0.7));
                        assert_eq!(pose.uniforms[4][2], 0.);
                    }
                    if t >= 0.5 {
                        let (at, _) = pose.contact.expect("room confirmed the strike");
                        let point = DVec3::new(27.5, 0.7, 0.7);
                        assert!((at + owner).distance(point) < 1e-5);
                    }
                    let at = pose.position + owner;
                    if let Some(p) = last {
                        peaks = peaks.max(at.distance(p) / dt);
                    }
                    last = Some(at);
                    prev = t;
                }
                assert!(gap < 1e-5);
                assert!(peaks < 36.);
                // When a snapshot straddles contact, land on that beat.
                let mut flight = Flight::new(kind, 0., 19);
                for ticks in [27, 24, 21, 18] {
                    flight.sample(sweep(action, ticks, dt), |_| false);
                }
                let hit = flight.sample(sweep(action, 12, dt), |_| false);
                assert_eq!(hit.uniforms[2][3], 0.5);
                assert!(talons_at(&hit).distance(DVec3::new(7., 0.7, 0.7)) < 1e-5);
            }
        }
    }

    #[test]
    fn greet_on_the_shoulder_then_release_for_a_cast() {
        use game_sim::mobpit::companion::{GREETING, GREETING_STEP};
        for kind in [HAWK, OWL] {
            for (fps, reduced) in [(30, false), (60, true), (120, false)] {
                let mut flight = Flight::new(kind, 0., 17);
                let dt = 1. / f64::from(fps);
                let mut peak_bow = 0.0_f32;
                let mut peak_cant = 0.0_f32;
                let mut bill = 0.0_f32;
                let mut blink = false;
                let mut last = None;
                for i in 0..fps * 5 / 2 {
                    let tick = i * 30 / fps;
                    let stamp = GREETING - tick as u8 / GREETING_STEP;
                    let mut f = frame(stamp, dt);
                    f.reduced = reduced;
                    let (shoulder, yaw) = f.socket.unwrap();
                    let pose = flight.sample(f, |_| false);
                    assert!(pose.contact.is_none());
                    let [bow, cant, ..] = pose.uniforms[6];
                    let gaze = pose.uniforms[1][3];
                    if let Some(prev) = last {
                        let delta: f32 = gaze - prev;
                        assert!(delta.abs() < 0.26, "{kind} at {fps}, {i} jumped {delta}");
                    }
                    last = Some(gaze);
                    if i * 10 < fps * 11 {
                        continue;
                    }
                    let grip = DVec3::from_array(talons::GRIP.map(f64::from));
                    let at = pose.position + DQuat::from_rotation_y(yaw) * grip * talons::SCALE;
                    assert!(at.distance(shoulder) < 1e-6);
                    peak_bow = peak_bow.max(bow);
                    peak_cant = peak_cant.max(cant.abs());
                    let [opening, throat, ..] = pose.uniforms[7];
                    if opening > 0.02 {
                        assert!(i * 2 >= 4 * fps && throat > 0.2);
                    }
                    bill = bill.max(opening);
                    if i * 2 >= fps * 3 {
                        assert!(gaze < -0.90);
                        blink |= pose.uniforms[4][0] > 0.9;
                    }
                }
                assert!(blink);
                assert!((0.115..0.23).contains(&bill));
                if reduced {
                    assert!(peak_bow < 0.50 && peak_cant < 0.13);
                } else if kind == OWL {
                    assert!(peak_cant > 0.29);
                } else {
                    assert!(peak_bow > 0.57);
                }
                for i in 0..=fps / 2 {
                    let strike =
                        flight.sample(sweep(STOOP, FLIGHT - (i * 30 / fps) as u8, dt), |_| false);
                    if i == fps / 2 {
                        assert!(strike.contact.is_some());
                        assert_eq!(strike.uniforms[6], [0.; 4]);
                        assert_eq!(strike.uniforms[7][..2], [0.; 2]);
                        assert!(talons_at(&strike).distance(DVec3::new(7., 0.7, 0.7)) < 1e-5);
                    }
                }
            }
        }
    }

    #[test]
    fn reversing_or_jumping_away_releases_the_last_pad() {
        for (fps, reduced) in [(30, false), (60, true), (120, false)] {
            let dt = 1. / f64::from(fps);
            for (angle, recall) in [
                (-PI, false),
                (-PI * 0.5, false),
                (PI * 0.5, false),
                (PI, false),
                (PI, true),
            ] {
                let mut flight = Flight::new(OWL, 0., 71);
                let mut prior = DVec3::ZERO;
                for _ in 0..fps {
                    let mut f = frame(0, dt);
                    f.reduced = reduced;
                    prior = flight.sample(f, |_| true).position;
                }
                assert_eq!(flight.perched(), 1.);
                let mut airborne = false;
                for tick in 0..fps * 3 / 2 {
                    let greet = recall && tick * 8 >= fps;
                    let mut f = frame(
                        if greet {
                            game_sim::mobpit::companion::GREETING
                        } else {
                            0
                        },
                        dt,
                    );
                    f.reduced = reduced;
                    f.face = angle;
                    f.speed = if greet { 0. } else { 4.2 };
                    f.still = greet;
                    let base = f.socket.unwrap().0;
                    f.socket = Some((DQuat::from_rotation_y(angle) * base, angle));
                    let p = flight.sample(f, |_| false).position;
                    assert!(
                        p.x.hypot(p.z) > 0.202,
                        "crossed the keeper at {angle}, {tick}/{fps}"
                    );
                    if tick == 0 {
                        assert!(p.z > if angle == -PI * 0.5 { 0.26 } else { 0.21 });
                    }
                    let speed = p.distance(prior) / dt;
                    assert!(
                        speed < 12.5,
                        "instant handoff at {angle}, {tick}/{fps}: {speed}"
                    );
                    airborne |= flight.perched() == 0.;
                    prior = p;
                }
                assert!(airborne, "depart before accepting a new greeting");
                assert_eq!(flight.perched(), f64::from(recall));
            }
        }
    }

    #[test]
    fn a_last_second_change_of_heading_keeps_the_approach_outside_the_face() {
        // Turn at the speed of a grounded keeper with a 180 degree
        // change of aim just as the feet come down.
        use game_sim::mobpit::companion::GREETING;
        for fps in [30, 60, 120] {
            let dt = 1. / f64::from(fps);
            for angle in [-PI, PI] {
                let mut flight = Flight::new(HAWK, 0., 12);
                let mut yaw = 0.;
                for tick in 0..fps * 5 / 4 {
                    let mut f = frame(GREETING, dt);
                    if tick * 10 > fps * 6 {
                        f.face = angle;
                    }
                    yaw += ((f.face - yaw) * gain(22., dt)).clamp(-22. * dt, 22. * dt);
                    let pad = DQuat::from_rotation_y(yaw) * f.socket.unwrap().0;
                    f.socket = Some((pad, yaw));
                    let p = flight.sample(f, |_| false).position;
                    if flight.perched() > 0.83 {
                        assert!(
                            p.dot(right(yaw)) > 0.21,
                            "approached inside the shoulder at {tick}/{fps}"
                        );
                    }
                }
                assert_eq!(flight.perched(), 1.);
            }
        }
    }

    #[test]
    fn land_on_a_turning_shoulder_then_take_off_into_a_stoop() {
        let mut flight = Flight::new(HAWK, 0., 17);
        let dt = 1. / 60.;
        let mut last = DVec3::ZERO;
        for i in 0..360 {
            let mut f = frame(0, dt);
            let yaw = i as f64 * dt * 1.13;
            let shoulder = right(yaw) * 0.193 + DVec3::Y * (1.5 + 0.03 * yaw.cos());
            f.face = yaw;
            f.socket = Some((shoulder, yaw));
            let pose = flight.sample(f, |_| false);
            if i > 0 {
                assert!(pose.position.distance(last) < 0.11);
            }
            if i >= 272 {
                let grip = DVec3::from_array(talons::GRIP.map(f64::from));
                let contact = pose.position + DQuat::from_rotation_y(yaw) * grip * talons::SCALE;
                assert!(contact.distance(shoulder) < 1e-6);
                let expected = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_z(talons::PITCH);
                assert!(pose.rotation.dot(expected).abs() > 1. - 1e-8);
            }
            last = pose.position;
        }
        for i in 0..=30 {
            let pose = flight.sample(sweep(STOOP, 30 - (i / 2) as u8, dt), |_| false);
            if i == 0 {
                assert!(pose.position.distance(last) < 0.001);
            }
            if i == 30 {
                assert!(talons_at(&pose).distance(DVec3::new(7., 0.7, 0.7)) < 1e-5);
            }
        }
    }

    #[test]
    fn repeating_contact_cannot_drag_the_impact_or_redirect_the_bank() {
        let dt = 1. / 60.;
        let mut bird = Flight::new(HAWK, 0., 77);
        let approach = |ticks| {
            let mut pass = sweep(STOOP, ticks, dt);
            pass.target = u32::from_le_bytes([9, 0, 7, 0]);
            pass
        };
        for n in 0..30 {
            bird.sample(approach(FLIGHT - n / 2), |_| false);
        }
        let hit = bird.sample(approach(15), |_| false);
        assert!(talons_at(&hit).distance(DVec3::new(0.9, 0.7, 0.)) < 1e-6);
        let shift = DVec3::new(0.15, 0., 0.21);
        let mut repeated = sweep(STOOP, 15, 0.);
        repeated.owner = shift;
        repeated.target = 0;
        let same = bird.sample(repeated, |_| false);
        assert!((talons_at(&same) + shift).distance(talons_at(&hit)) < 1e-6);
        assert!(same.rotation.dot(hit.rotation).abs() > 1. - 1e-6);
    }

    #[test]
    fn cancelled_pass_releases_the_talons_and_banks_at_flight_speed() {
        for fps in [30, 60, 120] {
            let dt = 1. / f64::from(fps);
            let mut flight = Flight::new(HAWK, 0., 3);
            for n in 0..fps / 2 {
                flight.sample(sweep(STOOP, FLIGHT - (n * 30 / fps) as u8, dt), |_| false);
            }
            let at = flight.last;
            let mut prior = flight.sample(frame(0, dt), |_| false);
            assert!(prior.position.distance(at) < 1e-6);
            assert!(prior.contact.is_none());
            assert!(prior.uniforms[1][2] > 0.8);
            assert_eq!(&prior.uniforms[2][..3], &[0.; 3]);
            for _ in 0..fps * 2 / 3 {
                let pose = flight.sample(frame(0, dt), |_| false);
                assert!(pose.position.distance(prior.position) / dt < 36.);
                assert!((pose.uniforms[1][2] - prior.uniforms[1][2]).abs() < 24. * dt as f32);
                prior = pose;
            }
            assert!(prior.position.length() < 2.7);
            assert!(prior.uniforms[1][2] < -1.);
            assert!(flight.dive.is_none());
        }
    }

    #[test]
    fn a_short_pass_over_the_far_shoulder_leaves_headroom() {
        for kind in [HAWK, OWL] {
            for reduced in [false, true] {
                let dt = 1. / 60.;
                let mut bird = Flight::new(kind, 0., 27);
                for _ in 0..270 {
                    let mut idle = frame(0, dt);
                    idle.reduced = reduced;
                    bird.sample(idle, |_| false);
                }
                for n in 0..60 {
                    let mut pass = sweep(STRIKE, FLIGHT - n / 2, dt);
                    pass.target = u32::from_le_bytes([0, 12, 7, 0]);
                    pass.reduced = reduced;
                    let pose = bird.sample(pass, |_| false);
                    let p = pose.position;
                    let head = DVec3::new(0., 1.69, 0.);
                    assert!(p.distance(head) > 0.205, "{n}: {p:?}");
                    assert!(p.x.hypot(p.z) > 0.17 || p.y > 1.97, "{n}: {p:?}");
                    if n == 30 {
                        assert!(talons_at(&pose).distance(DVec3::new(0., 0.7, -1.2)) < 1e-5);
                    }
                }
            }
        }
    }

    #[test]
    fn mend_faces_the_player_and_reduced_motion_quiets_the_hover() {
        let mut full = Flight::new(OWL, 0., 27);
        let mut reduced = Flight::new(OWL, 0., 27);
        for i in 0..90 {
            let dt = 1. / 60.;
            let a = full.sample(frame(0, dt), |_| false);
            let mut quiet = frame(0, dt);
            quiet.reduced = true;
            let b = reduced.sample(quiet, |_| false);
            if i > 0 {
                assert!(b.bob.abs() <= a.bob.abs() * 0.2 + 1e-7);
            }
        }
        for i in 0..=15 {
            let pose = full.sample(sweep(MEND, FLIGHT - i, 1. / 30.), |_| false);
            assert!(pose.position.length() < 3.);
            if i == 15 {
                assert!(forward(full.yaw).dot(-pose.position) > 0.65);
                assert!(pose.uniforms[2][1] > 0.9);
                assert!(pose.contact.is_none());
            }
        }
    }
}
