//! A phase is one stride. During stance the foot retreats at ground
//! speed. During swing it recovers along an arc. Solve the elbow or stifle
//! on the appropriate side of the shoulder-to-wrist line on each frame.
use super::mesh::ease;
use super::placement::{Foot, Plane, Root, Travel};
use super::*;
use crate::companion_clock::Clock;
use crate::greeting::Greeting;
use game_sim::mobpit::companion::{CHARGE, POUNCE};
use glam::Vec2;
use std::f32::consts::TAU;

mod limbs;
use limbs::Placement;

pub(crate) struct Stride {
    pub dt: f32,
    pub speed: f32,
    pub level: u16,
    pub state: u8,
    pub guarding: bool,
    pub swimming: bool,
    pub descent: f32,
    pub exposure: wet::Exposure,
    pub reduced: bool,
    pub root: Root,
    /// Owner relative to the displayed root, in world metres (Z up).
    pub owner: glam::Vec3,
}

pub(crate) struct Pose {
    pub rows: [[f32; 4]; 16],
    /// Each sole's local centre, elevation and load for the ground shadow.
    pub contacts: [[f32; 4]; 4],
    pub landed: [bool; 4],
    pub spray: wet::Spray,
    pub progress: f32,
}

/// Rotate the rib cage about its centre as the shoulders and pelvis
/// take different heights. Keep breathing and the seated curl local.
/// The skin, gaze, tail clearance and four leg mounts share this frame.
struct Back {
    shoulder: Vec2,
    hip: Vec2,
    sin: f32,
    shorten: f32,
}

impl Back {
    fn new(breed: Breed, front: f32, rear: f32, sit: f32) -> Self {
        let shoulder = Vec2::from(breed.leg(false)[0]);
        let hip = Vec2::from(breed.leg(true)[0]);
        let rise = front - rear;
        let tilt = ease(0.032, 0.13, rise.abs()) * (1. - ease(0., 0.4, sit));
        let sin = (rise / (shoulder.x - hip.x)).clamp(-0.64, 0.64) * tilt;
        Self {
            shoulder,
            hip,
            sin,
            shorten: (1. - sin * sin).sqrt() - 1.,
        }
    }
    /// Extra correction beyond the vertical displacement of a pivot.
    /// See back_shift in the common colour and shadow skin.
    fn shift(&self, p: Vec2, front: bool) -> Vec2 {
        let pivot = if front { self.shoulder } else { self.hip };
        let y = p.y - 0.5 * (self.shoulder.y + self.hip.y);
        Vec2::new(
            self.shorten * p.x - self.sin * y,
            self.shorten * y + self.sin * (p.x - pivot.x),
        )
    }
}

impl Pose {
    /// Share the cross slope with a six-bit load for each foot. Plane::fit
    /// bounds the slope to ±0.87 and curl only changes the forward slope.
    /// A step of two leaves both signs unambiguous and keeps the slope
    /// within 0.000004 of the solver value. See paw in quadruped.wgsl.
    pub fn skin_rows(&self) -> [[f32; 4]; 16] {
        let mut rows = self.rows;
        // Share the tail's swim blend so paddling can't look planted,
        // even as the paws pass through the waterline on a bank.
        let swimming = rows[1][2].floor().max(0.) / 1024.;
        for (stance, contact) in rows[12..].iter_mut().zip(self.contacts) {
            let load = ease(0.32, 1., contact[3]) * (1. - swimming);
            stance[2] += 2. * (63. * load).round();
        }
        rows
    }

    /// The center of the head in model space. Track the neck and the
    /// skull while keeping the camera independent of eye or ear motion.
    pub fn face(&self, breed: Breed) -> [f32; 3] {
        let eye = match breed.0 {
            CAT => Vec2::new(0.062, 0.028),
            GOAT => Vec2::new(0.084, 0.032),
            _ => Vec2::new(0.072, 0.041),
        };
        self.landmark(breed, eye)
    }

    /// Two points on the fur and the outward direction. For the goat
    /// follow the cheek, below both the eye and the base of the horn.
    pub fn touch(&self, breed: Breed, side: f32) -> [[f32; 3]; 3] {
        let (front, back, angle): (f32, f32, f32) = match breed.0 {
            CAT => (0.464, 0.382, 0.47),
            GOAT => (0.479, 0.426, 1.99),
            _ => (0.483, 0.405, 0.51),
        };
        let [cx, cy] = breed.head_bind()[1];
        let (s, c) = angle.sin_cos();
        let at = |x, raise| {
            let [_, h, r, w] = super::mesh::section(breed.skull(), x);
            let p = breed.snout(glam::vec3(x, h + c * (r + raise), side * s * (w + raise)));
            self.skull_point(breed, p - glam::vec3(cx, cy, 0.))
        };
        [at(back, 0.), at(front, 0.), at(back, 0.1)]
    }

    fn landmark(&self, breed: Breed, point: Vec2) -> [f32; 3] {
        self.skull_point(breed, point.extend(0.))
    }

    fn skull_point(&self, breed: Breed, point: glam::Vec3) -> [f32; 3] {
        let [origin, skull] = breed.head_bind().map(Vec2::from);
        let [rise, rear, _, sit] = self.rows[1];
        let shift = Back::new(breed, rise, rear, sit).shift(origin, true);
        let [bend, pitch, turn, _] = self.rows[2];
        let tilt = if breed.0 == DOG {
            0.17 * turn.signum() * ease(0.43, 0.90, turn.abs()) * ease(0.055, 0.31, pitch)
        } else {
            0.
        };
        // The skull rolls a little ahead of the ear tips. Keep the
        // focus and the grazing probe on the same head as the skin.
        let response = if breed.0 == GOAT {
            0.49 * ease(-1.01, -0.34, bend)
        } else {
            0.87
        };
        let tilt = tilt - response * self.rows[14][3];
        let twist = 0.36 * turn.signum() * (turn.abs() - 0.43).max(0.);
        let rotated = orient(point, pitch, turn - twist, tilt);
        let local = skull - origin + rotated.truncate();
        let offset = Vec2::from_angle(bend).rotate(local);
        let side = Vec2::from_angle(twist).rotate(Vec2::new(offset.x, rotated.z));
        [
            origin.x + side.x - 0.055 * sit + shift.x,
            origin.y + offset.y + rise + shift.y,
            side.y,
        ]
    }
}

// Pitch the skull before yaw, matching the GPU. A curious dog also
// cocks its head toward the owner around its local forward axis.
fn orient(point: glam::Vec3, pitch: f32, turn: f32, tilt: f32) -> glam::Vec3 {
    let rolled = Vec2::from_angle(tilt).rotate(Vec2::new(point.y, point.z));
    let forward = Vec2::from_angle(pitch).rotate(Vec2::new(point.x, rolled.x));
    let side = Vec2::from_angle(turn).rotate(Vec2::new(forward.x, rolled.y));
    glam::vec3(side.x, forward.y, side.y)
}

const GOAT_NOSE: Vec2 = Vec2::new(0.669, 0.702);

/// At rest a goat reaches beyond the forefeet. Solve for the height of
/// its nose. Re-sample at the new horizontal reach on a grade.
fn grazing_bend(
    shoulder: Vec2,
    turn: f32,
    pitch: f32,
    age: f32,
    floor: impl Fn(Vec2) -> Option<f32>,
) -> f32 {
    let [origin, skull] = Breed(GOAT).head_bind().map(Vec2::from);
    let tip = orient((GOAT_NOSE - skull).extend(0.), pitch, turn, 0.);
    let axis = skull - origin + tip.truncate();
    let angle = axis.to_angle();
    let reach = axis.length();
    let mut bend = -1.53;
    let chew = 0.012 * (age * 6.4).sin();
    let lift = 0.066 * ease(0.38, 0.97, (age * 1.73).cos());
    for _ in 0..3 {
        let x = origin.x + shoulder.x + (bend + angle).cos() * reach;
        let ground = floor(Vec2::new(x, tip.z)).unwrap_or(shoulder.y + 0.052);
        let y = ground + 0.049 + chew + lift - (origin.y + shoulder.y);
        bend = ((y / reach).clamp(-0.994, 0.).asin() - angle).clamp(-1.91, -0.63);
    }
    bend
}
pub(crate) struct Motion {
    breed: Breed,
    phase: f32,
    previous: Option<Root>,
    feet: [Foot; 4],
    bank: f32,
    terrain: Vec2,
    turn: f32,
    attention: attention::Attention,
    age: f32,
    speed: f32,
    rest: f32,
    sit: f32,
    tail_lift: f32,
    water: f32,
    pant: f32,
    coat: wet::Coat,
    clock: Clock,
    visit: Greeting,
}

// One update of the clock, root and gait for all four feet and the
// upper body. Only Motion persists from one rendered frame to the next.
struct Cycle {
    input: Stride,
    travel: Travel,
    beat: attack::Action,
    shake: wet::Shake,
    distance: f32,
    pivot: f32,
    running: f32,
    moving: f32,
    length: f32,
    wave: f32,
    relax: f32,
    breath: f32,
    lower: f32,
    graze: f32,
}

/// The four contact planes determine a shared frame for the head,
/// leg mounts and tail. Gait fades the walking constraints during a leap.
struct Support {
    front: f32,
    rear: f32,
    gait: f32,
    back: Back,
}

impl Motion {
    pub fn new(breed: Breed, seed: u8) -> Self {
        Self {
            breed,
            phase: 0.285,
            previous: None,
            feet: [Foot::default(); 4],
            bank: 0.,
            terrain: Vec2::ZERO,
            turn: 0.,
            attention: attention::Attention::new(seed),
            age: f32::from(seed) * 0.113,
            speed: 0.,
            rest: 0.,
            sit: 0.,
            tail_lift: 0.,
            water: 0.,
            pant: 0.,
            coat: wet::Coat::default(),
            clock: Clock::default(),
            visit: Greeting::default(),
        }
    }

    /// Transfers of weight under a seated animal can press a print,
    /// but make no running sound. Attenuate the lighter hind pair and
    /// use the same speed as the gait, including in-place pivots.
    pub fn step_force(&self, foot: usize) -> f32 {
        let load = if foot < 2 { 1. } else { 0.62 };
        let weight = 0.34 + 0.66 * ease(0., 5.5, self.speed);
        load * weight * ease(0.16, 0., self.rest)
    }

    pub fn sample(&mut self, input: Stride, floor: impl Fn(Vec2) -> Option<f32>) -> Pose {
        let floor = |at| Plane::reachable(at, &floor);
        let cycle = self.advance(input);
        let feet = self.place_feet(&cycle, &floor);
        let body = self.follow_ground(&cycle, &feet, &floor);

        let quiet = if self.coat.drying_off() {
            0.
        } else {
            self.rest
        };
        let look = self.attention.update(
            self.breed,
            &cycle.input,
            self.age,
            quiet,
            cycle.moving,
            cycle.beat.striking,
        );
        let head = self.head(&cycle, &body, &look, &floor);
        let (wag, tail, swim) = self.tail(&cycle, &body, &look, &floor);
        let jaw = self.jaw(&cycle);
        let beat = &cycle.beat;
        let spark = match cycle.input.state >> 5 {
            POUNCE => beat.leap,
            CHARGE => beat.brace,
            // A negative cue pulls the tongue in on a bite. Only
            // positive values light up special attacks.
            _ => beat.bark - beat.bite,
        };

        let mut rows = [[0.; 4]; 16];
        rows[0] = [
            f32::from(self.breed.0),
            f32::from(cycle.input.level),
            self.age * cycle.relax,
            spark,
        ];
        // The tail lift never exceeds 0.29 m. Store the swim blend in
        // the integer part so both can act while stepping onto a bank.
        // The ears only fold under the hand on dry land. Reserve
        // negative whole steps here for the fold, leaving the fraction
        // and positive steps to the tail and swimming as before.
        let posture = if swim > 0. {
            1024. * swim
        } else {
            -(1024. * look.press).round()
        };
        rows[1] = [body.front, body.rear, posture + self.tail_lift, cycle.lower];
        rows[2] = head;
        rows[3] = [wag, tail, jaw, self.coat.uniform(cycle.input.guarding)];
        self.solve_legs(cycle, body, feet, look.eyes, rows)
    }

    fn advance(&mut self, mut input: Stride) -> Cycle {
        input.dt = input.dt.clamp(0., 0.12);
        let dt = input.dt;
        self.age = (self.age + dt) % 4096.;
        let action = input.state >> 5;
        self.visit.advance(
            game_sim::mobpit::companion::greeting(u32::from(input.state)),
            dt.into(),
        );
        let beat = attack::Action::at(self.breed, action, self.clock.advance(input.state, dt));
        let species = self.breed.0;
        let cat = species == CAT;
        let goat = species == GOAT;
        let travel = input.root.since(&mut self.previous, self.breed);
        // The body travels by interpolated, camera-independent metres. The
        // replicated speed is quantized and cannot hold a paw still in a turn.
        let distance = if travel.reset || dt == 0. {
            0.
        } else {
            travel.translation.length().max(travel.turn.abs() * 0.32)
        };
        let actual = if dt > 0. {
            (distance / dt).min(14.)
        } else {
            0.
        };
        let turn = if travel.reset || dt == 0. {
            0.
        } else {
            (travel.turn / dt).clamp(-6., 6.)
        };
        self.turn += (turn - self.turn) * (1. - (-8. * dt).exp());
        self.rest = if input.speed > 0.11
            || actual > 0.1
            || input.swimming
            || input.descent > 0.
            || action != 0
            || (input.guarding && input.state == 0)
        {
            0.
        } else if input.state != 0 {
            // Give the staggered settling steps time to finish without
            // sitting, grazing or shaking water onto the player's hand.
            (self.rest + dt).min(0.55)
        } else {
            self.rest + dt
        };
        // A pet entering view mid-stroke is already soaked, even if
        // this first sample has no elapsed time.
        if travel.reset && input.swimming {
            self.coat.wet = 1.;
        }
        let drying = self.coat.drying_off();
        let shake = self
            .coat
            .update(dt, input.swimming, input.exposure, self.rest, input.reduced);
        // Finish shaking off the water before looking back or sitting.
        if drying && !self.coat.drying_off() {
            self.rest = 0.;
        }
        let relax = if input.reduced { 0. } else { 1. };
        let resting = self.rest > if cat { 2.6 } else { 3.9 };
        let settle = resting && self.rest % attention::REST_CYCLE < if goat { 9. } else { 13. };
        let stand = if resting {
            1.21
        } else if goat {
            3.6
        } else {
            4.35
        };
        self.sit = (self.sit + dt * if settle { 1.23 } else { -stand }).clamp(0., 1.);
        let immersion = f32::from(input.swimming);
        self.water = if travel.reset {
            immersion
        } else {
            self.water + (immersion - self.water) * (1. - (-dt * 10.).exp())
        };
        let sit = ease(0., 1., self.sit) * relax;
        let idle = self.age;
        let estimated = 0.72 * actual + 0.28 * input.speed / self.breed.scale();
        self.speed += (estimated - self.speed) * (1. - (-15. * dt).exp());
        // A pivot or side-step needs shorter, quicker diagonal steps.
        // Measure the forward fraction using the same travel as the phase.
        let direction = if distance > 1e-6 {
            travel.translation.x / distance
        } else {
            1.
        };
        let pivot = (1. - ease(0.15, 0.90, direction)) * (1. - self.water);
        let running = ease(2.25, if goat { 4.6 } else { 5.6 }, self.speed) * (1. - pivot);
        let moving = ease(0.02, 0.66, self.speed).max(self.water);
        let length =
            if cat { 0.735 } else { 0.79 } + 0.29 * ease(0.1, 2.25, self.speed) + 0.57 * running;
        let steep = ease(0.12, 0.21, (self.terrain.x - self.terrain.y).abs());
        let length = length * (1. - 0.27 * steep);
        let length = length + pivot * (0.304 - length);
        let stride = length * moving;
        let progress = if stride > 0.015 {
            (distance / stride).min(dt * (if cat { 6.4 } else { 5.85 } + 1.98 * pivot))
        } else {
            0.
        };
        let tread = match species {
            CAT => 1.52,
            GOAT => 1.27,
            _ => 1.37,
        };
        let rate = tread + 0.71 * ease(0.16, 2.5, self.speed);
        self.phase = (self.phase + progress * (1. - self.water) + dt * rate * self.water).fract();
        let wave = self.phase * TAU;
        let breath = (idle * if cat { 3.7 } else { 2.91 }).sin() * relax;
        let lower = if goat { 0. } else { sit };
        let graze = if goat { sit } else { 0. };
        Cycle {
            input,
            travel,
            beat,
            shake,
            distance,
            pivot,
            running,
            moving,
            length,
            wave,
            relax,
            breath,
            lower,
            graze,
        }
    }

    fn follow_ground(
        &mut self,
        cycle: &Cycle,
        poses: &[Placement; 4],
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> Support {
        let Cycle {
            moving,
            running,
            wave,
            relax,
            breath,
            lower,
            graze,
            ..
        } = *cycle;
        let input = &cycle.input;
        let dt = input.dt;
        let beat = &cycle.beat;
        let cat = self.breed.0 == CAT;
        let goat = self.breed.0 == GOAT;
        let bounce = -(if cat { 0.011 } else { 0.018 }) * (2. * wave - 0.28).sin()
            + (if goat { 0.047 } else { 0.033 }) * running * (wave - 0.4).sin();
        let lift = moving * bounce * (1. - self.water) * (1. - beat.extension) * (1. - beat.plant);
        let spine = beat.spine();
        let mut front = lift + spine.x + 0.006 * breath + 0.01 * lower - 0.054 * graze;
        let mut rear = lift + spine.y - (if cat { 0.241 } else { 0.322 }) * lower;
        // A little rise on each pull, with the pelvis following.
        let heave = self.water * relax * (wave * 2. - 0.81).sin();
        front += 0.011 * heave;
        rear -= 0.004 * heave;
        let dropping = input.descent > 0.;
        let tuck_air = ease(0., 0.36, input.descent);
        front -= 0.033 * tuck_air;
        rear += 0.047 * tuck_air;
        // The spine follows the support polygon. Separate the terrain
        // response from a leap or a high-stepping front leg.
        let support = poses.map(|p| p.plane.height);
        // At a steep bank the front legs flex and the hind legs reach.
        // Limit the rise across the rib cage, keeping each foot on its
        // own support. Never shear the whole spine to span a step.
        let gait = if dropping || input.swimming {
            0.
        } else {
            moving * (1. - beat.extension) * (1. - beat.plant)
        };
        let shoulder = Placement::support(&poses[..2], self.breed.leg(false), gait, floor);
        let hip = Placement::support(&poses[2..], self.breed.leg(true), gait, floor);
        let center = (shoulder + hip) * 0.5;
        let limit = if cat { 0.09 } else { 0.115 } + 0.049 * gait;
        let slope = (shoulder - center).clamp(-limit, limit);
        // Crouch toward the low side once the spine stops tilting.
        let center = center - 0.74 * ((shoulder - center).abs() - limit).max(0.) * (1. - gait);
        // Follow the bank without giving every step of the feet to
        // the spine. Keep jumps and the breathing rhythm independent.
        let ground = Vec2::new(center + slope, center - slope);
        self.terrain = if cycle.travel.reset {
            ground
        } else {
            let adjustment = (ground - self.terrain) * (1. - (-dt * 25.).exp());
            self.terrain + adjustment.clamp(Vec2::splat(-dt * 3.5), Vec2::splat(dt * 2.6))
        };
        front += self.terrain.x;
        let pelvis = self.terrain.y;
        rear += pelvis;
        // Once the hind feet have tucked forward they stop supporting
        // the pelvis. Transfer weight onto the ground below the rump.
        if lower > 0.3 {
            if let Some(seat) = floor(Vec2::new(-0.153, 0.)) {
                rear += ease(0.3, 0.96, lower) * (seat - pelvis).clamp(-0.085, 0.10);
            }
        }
        let roll = 0.062 * wave.sin() * self.water * relax;
        let bank = (roll
            + (support[0] - support[1] + support[2] - support[3]) * 0.82
            + self.turn * 0.026 * moving)
            .clamp(-0.19, 0.19);
        self.bank += (bank - self.bank) * (1. - (-11. * dt).exp());
        Support {
            front,
            rear,
            gait,
            back: Back::new(self.breed, front, rear, lower),
        }
    }

    fn head(
        &self,
        cycle: &Cycle,
        body: &Support,
        look: &attention::Look,
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> [f32; 4] {
        let Cycle {
            relax,
            breath,
            lower,
            graze,
            moving,
            ..
        } = *cycle;
        let idle = self.age;
        let shake = &cycle.shake;
        let beat = &cycle.beat;
        let (brace, bark, impact) = (beat.brace, beat.bark, beat.impact);
        let back = &body.back;
        let blink = look.blink.max(0.96 * shake.squint * relax);
        let mut neck = 0.034 * breath + 0.16 * lower - 0.58 * brace - 0.21 * impact
            + 0.13 * bark
            + 0.17 * self.water
            - 0.533 * beat.headbutt
            - 0.123 * beat.bite
            + 0.093 * beat.rake
            + 0.082 * look.greeting;
        let mut pitch = look.head.y - 0.105 * lower * look.greeting - 0.49 * brace
            + 0.20 * impact
            + 0.12 * bark
            - 0.16 * moving
            - 0.468 * beat.headbutt;
        let mut yaw = look.head.x + 0.047 * self.turn + 0.39 * shake.head;
        // Sample the air between pants. One small lift spans the short
        // sniffs at the nose. Keep the eyes on the owner during a greeting.
        if self.breed.0 == DOG && lower > 0. {
            let phase = idle * muzzle::PAUSE_RATE;
            let sniff = lower * (1. - look.greeting) * ease(0.62, 0.97, phase.cos());
            pitch += 0.039 * sniff;
            yaw += 0.043 * sniff * (phase * 3.).sin();
        }
        neck += 0.21 * back.sin;
        if graze > 0. {
            yaw += graze * (0.158 * (idle * 1.35).sin() - yaw);
            let chew = 0.62 + 0.045 * (idle * 2.71).sin();
            let shoulder =
                back.shift(self.breed.head_bind()[0].into(), true) + Vec2::Y * body.front;
            let bend = grazing_bend(shoulder, yaw, chew, idle, floor);
            pitch += graze * (chew - pitch);
            neck += graze * (bend - neck);
        }
        [neck, pitch, yaw, blink]
    }

    fn tail(
        &mut self,
        cycle: &Cycle,
        body: &Support,
        look: &attention::Look,
        floor: &impl Fn(Vec2) -> Option<f32>,
    ) -> (f32, f32, f32) {
        let Cycle {
            lower,
            running,
            breath,
            relax,
            ..
        } = *cycle;
        let idle = self.age;
        let cat = self.breed.0 == CAT;
        let goat = self.breed.0 == GOAT;
        let wag = if self.breed.0 == DOG {
            (0.32 - 0.205 * lower + 0.17 * cycle.beat.bark + 0.19 * look.greeting)
                * (idle * 8.31).cos()
        } else if cat {
            (0.31 * (idle * 2.4).cos() + 0.12 * (idle * 5.23).cos()) * (1. - 0.83 * lower)
                + 0.093 * look.greeting * (idle * 4.17).sin()
        } else {
            0.43 * (idle * 10.1).sin() * ease(0.17, 0.74, (idle * 1.19).cos())
        };
        let tail = if cat {
            0.71 * running * (1. - lower)
        } else {
            (-0.41 * running - 0.15 - 0.06 * breath) * (1. - lower)
        };
        // The brush follows the water instead of the running cadence.
        // Leave enough rotation for the tail already curled under a sit.
        let swim = (self.water * (1. - lower) * 1024.).round() / 1024.;
        let tail = tail * (1. - swim) + (0.14 * f32::from(goat) + 0.019 * breath) * swim;
        let wag = wag * relax * (1. - 0.79 * swim) + 0.28 * cycle.shake.tail;
        let clearance = if cycle.input.swimming {
            0.
        } else {
            tail::clearance(
                self.breed,
                tail::Swing {
                    lower,
                    swim,
                    rear: {
                        let [x, y, _, _] = self.breed.tail()[0];
                        body.back.shift(Vec2::new(x, y), false) + Vec2::Y * body.rear
                    },
                    wag,
                    bend: tail,
                    age: idle * relax,
                    turn: self.turn,
                },
                floor,
            )
        };
        // Lift immediately over a rock, ease down on the far side.
        self.tail_lift = if cycle.travel.reset {
            clearance
        } else {
            clearance + (self.tail_lift - clearance).max(0.) * (-cycle.input.dt * 12.).exp()
        };
        (wag, tail, swim)
    }

    fn jaw(&mut self, cycle: &Cycle) -> f32 {
        let Cycle {
            lower,
            graze,
            running,
            breath,
            relax,
            ..
        } = *cycle;
        let idle = self.age;
        let dt = cycle.input.dt;
        let syllable = |a, b, c, d| self.visit.pulse(a, b, c, d) as f32 * relax;
        if self.breed.0 == DOG {
            // Pant more quickly than the rib cage moves. Pause for a
            // few quiet breaths once seated, and close up to swim.
            let pause = lower * ease(-0.06, 0.67, (idle * muzzle::PAUSE_RATE).cos()) * relax;
            let flutter = 0.021 * (idle * 9.6).sin() * relax;
            let pant = 0.119 + 0.017 * breath + flutter + 0.067 * running;
            // Tuck the tongue before the first turn of a shake.
            let closing = self.coat.drying_off() && self.rest > 0.35;
            let target = if cycle.input.swimming || closing {
                0.
            } else {
                let huff = syllable(1.11, 1.29, 1.38, 1.53);
                let sniff = syllable(1.39, 1.72, 1.94, 2.15);
                (pant * (1. - pause) + 0.026 * huff) * (1. - sniff)
            };
            // A slower first breath on leaving water keeps the tongue from
            // snapping out as paddling gives way to a run. Let the bark and
            // bite override the breathing rate so the jaws meet on contact.
            self.pant = if cycle.travel.reset {
                target
            } else {
                self.pant + (target - self.pant).clamp(-0.68 * dt, 0.36 * dt)
            };
            cycle.beat.dog_jaw(self.pant + 0.21 * cycle.beat.bark)
        } else {
            let voice = if self.breed.0 == CAT {
                // A closed-mouth trill. Lift the whisker pads without
                // opening the mouth for the longer purr.
                0.016 * syllable(1.13, 1.31, 1.45, 1.64)
            } else {
                0.106 * syllable(1.145, 1.35, 1.62, 1.99)
            };
            (0.042 + 0.034 * (idle * 6.4).sin()) * graze + (0.14 * cycle.beat.impact).max(voice)
        }
    }
}

#[cfg(test)]
mod tests;
