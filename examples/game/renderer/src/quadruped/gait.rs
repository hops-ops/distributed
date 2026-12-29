//! A phase is one stride. During stance the foot retreats at ground
//! speed. During swing it recovers along an arc. Solve the elbow or stifle
//! on the appropriate side of the shoulder-to-wrist line on each frame.
use super::mesh::ease;
use super::placement::{Foot, Goal, Plane, Root, Step};
use super::*;
use crate::companion_clock::Clock;
use game_sim::mobpit::companion::{CHARGE, POUNCE};
use glam::Vec2;
use std::f32::consts::{PI, TAU};

type Point = [f32; 2];
type Leg = [Point; 4];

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

    fn landmark(&self, breed: Breed, point: Vec2) -> [f32; 3] {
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
fn orient(point: Vec2, pitch: f32, turn: f32, tilt: f32) -> glam::Vec3 {
    let (sin, cos) = tilt.sin_cos();
    let forward = Vec2::from_angle(pitch).rotate(Vec2::new(point.x, point.y * cos));
    let side = Vec2::from_angle(turn).rotate(Vec2::new(forward.x, point.y * sin));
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
    let tip = orient(GOAT_NOSE - skull, pitch, turn, 0.);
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

#[derive(Default, Clone, Copy)]
struct Placement {
    at: Vec2,
    plane: Plane,
    lift: f32,
    curl: f32,
    fold: f32,
}

impl Placement {
    // The scapula travels part of the way with the pad. Solve the
    // remaining reach from the hip or shoulder on the moving spine.
    const GLIDE: f32 = 0.14;

    /// Estimate the height at which this pair can still touch down.
    /// The lowest planted paw matters more than an airborne neighbour.
    fn support(pair: &[Self], leg: Leg, walking: f32, floor: &impl Fn(Vec2) -> Option<f32>) -> f32 {
        let [hip, elbow, hock, toe] = leg;
        let base = (pair[0].plane.height + pair[1].plane.height) * 0.46;
        let reach = len(hip, elbow) + len(elbow, hock) + len(hock, toe) + 0.04;
        let limit = |p: Self| {
            let dx = (1. - Self::GLIDE) * (p.at.x - toe[0]) + toe[0] - hip[0];
            let extension = (reach * reach - dx * dx).max(0.).sqrt();
            p.plane.height + p.lift + toe[1] + extension - hip[1]
        };
        let low = limit(pair[0]).min(limit(pair[1]));
        // A foot at full extension may already have passed the lip
        // of a ramp. Bias the estimate back under its shoulder or hip.
        let base = base - 0.82 * (base - low).clamp(0., 0.072) * walking;
        let bias = 0.53 * walking * ease(0.02, 0.077, base.abs());
        if bias > 0. {
            let under = floor(Vec2::new(hip[0], 0.)).unwrap_or_default();
            base + bias * (under - base)
        } else {
            base
        }
    }

    /// If the terrain falls away under a moving foot, release the pad
    /// before it pulls the shoulder or pelvis out of the torso.
    fn release(&mut self, leg: Leg, mount: Vec2, walking: f32) {
        if walking <= 0. {
            return;
        }
        let [hip, elbow, hock, toe] = leg;
        let length = len(hip, elbow) + len(elbow, hock) + len(hock, toe) + 0.068;
        let dx = self.at.x - mount.x;
        let reach = (length * length - dx * dx).max(0.).sqrt();
        let shortage = mount.y - reach - toe[1] - self.plane.height - self.lift;
        self.lift += shortage.max(0.) * walking;
    }

    /// Orient the sole about the contact point on a bank. Once airborne
    /// it curls around the carpus or hock instead. Solve from that pad
    /// back to the shoulder or hip, keeping all three lengths fixed.
    fn solve(self, leg: Leg, hind: bool, leap: f32, lower: f32, mount: Vec2) -> (Leg, Vec2) {
        let [hip, elbow, hock, toe] = leg;
        let Self {
            at,
            lift,
            plane,
            curl,
            fold,
        } = self;
        // Clear the shelf, then spend only the height still available
        // below the shoulder. Adding the full arc to an uphill step
        // can take the wrist above its own shoulder.
        let room = mount.y - plane.height - hock[1] - 0.098;
        let lift = lift.min(room.max(0.024));
        let up = (lift - leap * 0.651).max(0.);
        let grade = plane.grade * ease(0.1, 0.01, lift) + Vec2::X * curl;
        let cos = (1. + curl * curl).sqrt().recip();
        let pad = Vec2::new(
            at.x + hock[1] * curl * cos,
            plane.height + lift + toe[1] + hock[1] * (1. - cos),
        );
        let axis = Vec2::from(hock) - Vec2::from(toe);
        let joint = Vec2::new(
            at.x + axis.x - 0.25 * up + 0.018 * curl + leap * if hind { 0.036 } else { -0.022 },
            plane.height + lift + hock[1] + 0.17 * up - 0.017 * leap,
        );
        // Measure from the rotated pad centre. A sitting hock folds back
        // along the ground without lengthening the metatarsals as the paw
        // comes forward.
        let normal = (1. + grade.length_squared()).sqrt().recip();
        let centre = pad - toe[1] * Vec2::new(grade.x * normal, 1. - normal);
        let length = axis.length();
        let mut line = joint - centre;
        if fold > 0. {
            let rest = Vec2::new(-length, 0.01 - grade.x * length);
            line = line.lerp(rest, fold * (0.48 + 0.52 * lower));
        }
        let a = len(hip, elbow);
        let b = len(elbow, hock);
        let reach = a + b - 0.004;
        // Unfold the wrist before the scapula needs to glide. Keep a
        // little bend at full extension and at a tight tuck on a ledge.
        let mut axis = line.normalize_or(Vec2::Y);
        let needed = mount - centre;
        let excess = (needed - length * axis).length() - reach;
        if excess > 0. {
            let turn = excess / (0.038 + excess);
            axis = axis
                .lerp(needed.normalize_or(Vec2::Y), turn)
                .normalize_or(axis);
        }
        let wrist = centre + length * axis;
        let mut up = mount - wrist;
        up.y = up.y.max(0.061);
        let extension = up.length().clamp(0.35 * reach, reach);
        let start = wrist + extension * up.normalize_or(Vec2::Y);
        let hinge = knee(start.to_array(), wrist.to_array(), a, b, hind);
        (
            [start.to_array(), hinge, wrist.to_array(), pad.to_array()],
            grade,
        )
    }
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
}

fn len([x, y]: Point, b: Point) -> f32 {
    (x - b[0]).hypot(y - b[1])
}

fn knee([x, y]: Point, end: Point, a: f32, b: f32, hind: bool) -> Point {
    let (dx, dy) = (end[0] - x, end[1] - y);
    let d = dx.hypot(dy).max(0.0001);
    let t = ((a * a - b * b + d * d) / (2. * d)).clamp(0., a);
    let h = (a * a - t * t).max(0.).sqrt() * if hind { 1. } else { -1. };
    [x + (dx * t - dy * h) / d, y + (dy * t + dx * h) / d]
}

fn pad(phase: f32, length: f32, stance: f32, height: f32) -> Point {
    let reach = length * stance * 0.5;
    if phase < stance {
        return [reach - phase * length, 0.];
    }
    let u = (phase - stance) / (1. - stance);
    let lift = (u * PI).sin().max(0.);
    // Recover one stride in world space. Subtract the distance the
    // shoulder travels so heel and toe meet stance at ground speed.
    let advance = u * u * (3. - 2. * u) - u * (1. - stance);
    [length * advance - reach, height * lift.powf(1.24)]
}

// Keep alternating strokes even at a gallop. The hind pair starts
// just ahead of the opposite forepaw. Push down and back, then
// tuck the wrist and recover forward close to the chest.
fn paddle(wave: f32, hind: bool, side: f32) -> (Vec2, f32) {
    let stroke = wave + if hind { TAU * 0.61 } else { 0. } + side * PI;
    let (s, c) = stroke.sin_cos();
    let sweep = if hind {
        Vec2::new(-0.056 + 0.144 * c, 0.14 - 0.075 * s - 0.021 * c)
    } else {
        Vec2::new(0.057 + 0.173 * c, 0.154 - 0.09 * s - 0.026 * c)
    };
    (sweep, -0.25 + 0.34 * s + 0.07 * c)
}

fn write_leg(slots: &mut [[f32; 4]], [a, b, c, d]: Leg) {
    slots[0] = [a[0], a[1], b[0], b[1]];
    slots[1] = [c[0], c[1], d[0], d[1]];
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
        }
    }

    pub fn sample(&mut self, input: Stride, floor: impl Fn(Vec2) -> Option<f32>) -> Pose {
        let floor = |at| Plane::reachable(at, &floor);
        let mut pose = [[0.; 4]; 16];
        let dt = input.dt.clamp(0., 0.12);
        self.age = (self.age + dt) % 4096.;
        let action = input.state >> 5;
        let beat = attack::Action::at(self.breed, action, self.clock.advance(input.state, dt));
        let striking = beat.striking;
        let (brace, bark, impact, leap) = (beat.brace, beat.bark, beat.impact, beat.leap);
        let species = self.breed.0;
        let cat = species == CAT;
        let dog = species == DOG;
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
            || input.guarding
        {
            0.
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
        let quiet = if self.coat.drying_off() {
            0.
        } else {
            self.rest
        };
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
        let bounce = -(if cat { 0.011 } else { 0.018 }) * (2. * wave - 0.28).sin()
            + (if goat { 0.047 } else { 0.033 }) * running * (wave - 0.4).sin();
        let lift = moving * bounce * (1. - self.water) * (1. - beat.extension) * (1. - beat.plant);
        let lower = if goat { 0. } else { sit };
        let graze = if goat { sit } else { 0. };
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
        let mut poses = [Placement::default(); 4];
        let mut contacts = [[0.; 4]; 4];
        // As the walk resolves into diagonal pairs, shorten the
        // overlap. The forefoot leaves room for the hind toes to land.
        let walking = ease(2.16, 0.67, self.speed) * (1. - pivot);
        let stance = (if cat { 0.418 } else { 0.446 }) + 0.171 * walking - 0.16 * running;
        let stance = stance + (0.53 - stance) * pivot;
        let opening = (1. - walking) * 0.032 * (1. - pivot);
        for (i, plant) in poses.iter_mut().enumerate() {
            let hind = i >= 2;
            let other = (i % 2) as f32;
            let toe = self.breed.leg(hind)[3];
            // The order shifts continuously from four beats to diagonal
            // pairs. The gallop leads with one forelimb; goats bound.
            let walk = if hind { 0.75 } else { 0. } + other * 0.5;
            let trot = if hind { 0.5 } else { 0. } + other * 0.5;
            let reach = if goat { 0.07 } else { 0.155 };
            let gallop = if hind { 0.525 } else { 0. } + other * reach;
            let offset = trot + (walk - trot) * walking + (gallop - trot) * running;
            let phase = (self.phase + offset).fract();
            let clearance = if goat {
                0.114
            } else if cat {
                0.077
            } else {
                0.091
            };
            let [along, up] = pad(
                phase,
                length,
                stance,
                clearance * (1. - 0.39 * pivot) + 0.096 * running,
            );
            let water = self.water;
            let placement = if hind {
                (length * stance * 0.5 + 0.096 + toe[0]).max(opening)
            } else {
                opening
            };
            let range = along + placement * toe[0].signum();
            let land = Vec2::new(range, up);
            let (gait, paddle_curl) = if water > 0.0001 {
                let (sweep, curl) = paddle(wave, hind, other);
                (land.lerp(sweep, water), curl * water)
            } else {
                (land, 0.)
            };
            let gait = gait * moving;
            let reach = beat.foot(hind, other, gait);
            let rake = if i == 0 { beat.rake } else { 0. };
            // Tuck one hock at a time while the forelegs bear weight.
            // The same curve runs backwards on standing. The pad rises
            // before moving and settles after it is under the pelvis.
            let tuck_time = self.sit - 0.432 * other;
            let attacking = beat.extension > 0. || beat.plant > 0. || rake > 0.;
            let tuck = hind && lower > 0. && tuck_time > 0.025 && !attacking && water <= 0.02;
            let goal = if water > 0.02 {
                Goal::Free
            } else if attacking || tuck || dropping {
                Goal::Reach
            } else {
                Goal::Stride
            };
            let mut fold = 0.;
            let mut target = reach;
            if dropping {
                // Reach for the landing with the forelegs. Leave the
                // hind feet above the lip while the hips clear it.
                target = if hind {
                    Vec2::new(-0.093 * tuck_air, 0.056 + 0.093 * tuck_air)
                } else {
                    Vec2::new(0.067 + 0.089 * tuck_air, 0.021 + 0.074 * tuck_air)
                };
            } else if tuck {
                fold = ease(0.127, 0.39, tuck_time);
                let swing = ease(0.025, 0.133, tuck_time) * ease(0.498, 0.384, tuck_time);
                // On a quick push-off the chest has already passed over
                // the paw. Don't pull it forward into the trailing wrist.
                target.x = reach.x * (1. - fold) + (0.284 - 0.154 * moving) * fold;
                target.y = reach.y.max(0.059 * swing);
            }
            let home = Vec2::new(toe[0], (1. - 2. * other) * self.breed.half_track());
            let settle = self.rest > if hind == (other == 0.) { 0.12 } else { 0.305 };
            let mut advance = Vec2::X * target.x;
            if goal == Goal::Stride && pivot > 0. {
                // Reach into the turn. Keep left and right pads on their
                // own sides while the hips and shoulders counterstep.
                let step = travel.at(home) / distance.max(1e-6);
                let reach = (step * along * moving).clamp_length_max(0.142);
                let flank = home.y.signum();
                let width = (reach.y * flank).clamp(0.054 - home.y.abs(), 0.093);
                advance = advance.lerp(Vec2::new(reach.x, width * flank), pivot);
            }
            let (at, height) = self.feet[i].place(
                travel,
                Step {
                    home,
                    advance,
                    lift: target.y,
                    phase,
                    stance,
                    stride,
                    dt,
                    goal,
                    settle: settle && lower == 0.,
                },
            );
            let plane = if input.swimming || leap > 0.3 {
                Plane::default()
            } else {
                let support = Plane::fit(at, &floor);
                if dropping && support.height < 0. {
                    Plane::default()
                } else {
                    support
                }
            };
            let swing = ((phase - stance) / (1. - stance)).clamp(0., 1.);
            let curl = -0.54
                * (swing * PI * 1.43).sin()
                * (1. - water)
                * (1. - beat.extension)
                * (1. - beat.plant)
                * (1. - rake)
                + paddle_curl
                - 0.45 * rake
                - (if hind { 0.41 } else { 0.18 }) * leap;
            *plant = Placement {
                at,
                lift: height,
                plane,
                curl: curl * ease(0.01, 0.065, height),
                fold,
            };
        }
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
        let shoulder = Placement::support(&poses[..2], self.breed.leg(false), gait, &floor);
        let hip = Placement::support(&poses[2..], self.breed.leg(true), gait, &floor);
        let center = (shoulder + hip) * 0.5;
        let limit = if cat { 0.09 } else { 0.115 } + 0.049 * gait;
        let slope = (shoulder - center).clamp(-limit, limit);
        // Crouch toward the low side once the spine stops tilting.
        let center = center - 0.74 * ((shoulder - center).abs() - limit).max(0.) * (1. - gait);
        // Follow the bank without giving every step of the feet to
        // the spine. Keep jumps and the breathing rhythm independent.
        let ground = Vec2::new(center + slope, center - slope);
        self.terrain = if travel.reset {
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
        let look = self
            .attention
            .update(self.breed, &input, idle, quiet, moving, striking);
        let wag = if dog {
            (0.32 - 0.205 * lower + 0.17 * bark + 0.19 * look.greeting) * (idle * 8.31).cos()
        } else if cat {
            (0.31 * (idle * 2.4).cos() + 0.12 * (idle * 5.23).cos()) * (1. - 0.83 * lower)
                + 0.093 * look.greeting * (idle * 4.17).sin()
        } else {
            0.43 * (idle * 10.1).sin() * ease(0.17, 0.74, (idle * 1.19).cos())
        };
        let glance = look.eyes;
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
        let back = Back::new(self.breed, front, rear, lower);
        neck += 0.21 * back.sin;
        if graze > 0. {
            yaw += graze * (0.158 * (idle * 1.35).sin() - yaw);
            let chew = 0.62 + 0.045 * (idle * 2.71).sin();
            let shoulder = back.shift(self.breed.head_bind()[0].into(), true) + Vec2::Y * front;
            let bend = grazing_bend(shoulder, yaw, chew, idle, floor);
            pitch += graze * (chew - pitch);
            neck += graze * (bend - neck);
        }
        let tail = if cat {
            0.71 * running * (1. - lower)
        } else {
            (-0.41 * running - 0.15 - 0.06 * breath) * (1. - lower)
        };
        // The brush follows the water instead of the running cadence.
        // Leave enough rotation for the tail already curled under a sit.
        let swim = (self.water * (1. - lower) * 1024.).round() / 1024.;
        let tail = tail * (1. - swim) + (0.14 * f32::from(goat) + 0.019 * breath) * swim;
        let wag = wag * relax * (1. - 0.79 * swim) + 0.28 * shake.tail;
        let clearance = if input.swimming {
            0.
        } else {
            tail::clearance(
                self.breed,
                tail::Swing {
                    lower,
                    swim,
                    rear: {
                        let [x, y, _, _] = self.breed.tail()[0];
                        back.shift(Vec2::new(x, y), false) + Vec2::Y * rear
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
        self.tail_lift = if travel.reset {
            clearance
        } else {
            clearance + (self.tail_lift - clearance).max(0.) * (-dt * 12.).exp()
        };
        let jaw = if dog {
            // Pant more quickly than the rib cage moves. Pause for a
            // few quiet breaths once seated, and close up to swim.
            let pause = lower * ease(-0.06, 0.67, (idle * 0.982).cos()) * relax;
            let flutter = 0.021 * (idle * 9.6).sin() * relax;
            let pant = 0.119 + 0.017 * breath + flutter + 0.067 * running;
            // Tuck the tongue before the first turn of a shake.
            let closing = self.coat.drying_off() && self.rest > 0.35;
            let target = if input.swimming || closing {
                0.
            } else {
                pant * (1. - pause)
            };
            // A slower first breath on leaving water keeps the tongue from
            // snapping out as paddling gives way to a run. Let the bark and
            // bite override the breathing rate so the jaws meet on contact.
            self.pant = if travel.reset {
                target
            } else {
                self.pant + (target - self.pant).clamp(-0.68 * dt, 0.36 * dt)
            };
            beat.dog_jaw(self.pant + 0.21 * bark)
        } else {
            (0.042 + 0.034 * (idle * 6.4).sin()) * graze + 0.14 * impact
        };
        let spark = match action {
            POUNCE => leap,
            CHARGE => brace,
            // A negative cue pulls the tongue in on a bite. Only
            // positive values light up special attacks.
            _ => bark - beat.bite,
        };
        pose[0] = [
            f32::from(species),
            f32::from(input.level),
            idle * relax,
            spark,
        ];
        // The tail lift never exceeds 0.29 m. Store the swim blend in
        // the integer part so both can act while stepping onto a bank.
        pose[1] = [front, rear, 1024. * swim + self.tail_lift, lower];
        pose[2] = [neck, pitch, yaw, blink];
        pose[3] = [wag, tail, jaw, self.coat.uniform(input.guarding)];

        for hind in [false, true] {
            let rest = self.breed.leg(hind);
            let [hip, _, _, toe] = rest;
            let base = if hind { 2 } else { 0 };
            for side in 0..2 {
                let i = base + side;
                let foot = &mut poses[i];
                let at = foot.at;
                let advance = at.x - toe[0] - 0.284 * foot.fold;
                let expression = [
                    glance.x,
                    glance.y,
                    self.bank + 0.23 * shake.shoulders,
                    self.turn,
                ][i];
                let rise = if hind { rear } else { front };
                // The pelvis comes forward under the ribcage on sitting.
                // Match the shortened spine in the vertex shader.
                let tuck = if hind { 0.107 } else { -0.055 };
                let mount = Vec2::new(
                    hip[0] + Placement::GLIDE * advance + tuck * lower,
                    hip[1] + rise + self.bank * at.y,
                ) + back.shift(hip.into(), !hind);
                foot.release(rest, mount, gait);
                let load = if dropping {
                    0.
                } else {
                    ease(0.11, 0., foot.lift)
                };
                contacts[i] = [at.x + 0.014, foot.plane.height, at.y, load];
                let (leg, grade) = foot.solve(rest, hind, leap, lower, mount);
                pose[12 + i] = [at.y, grade.x, grade.y, expression];
                write_leg(&mut pose[4 + i * 2..], leg);
            }
        }
        Pose {
            rows: pose,
            spray: shake.spray,
            contacts,
            landed: std::array::from_fn(|i| {
                self.feet[i].touchdown(travel.reset || input.swimming, poses[i].lift)
            }),
            progress: beat.t,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::companion::{FLIGHT, GUARD};

    fn ground_stride(dt: f32, speed: f32, root: Root) -> Stride {
        Stride {
            dt,
            speed,
            root,
            level: 1,
            state: 0,
            guarding: false,
            swimming: false,
            descent: 0.,
            exposure: wet::Exposure::default(),
            reduced: false,
            owner: glam::Vec3::ZERO,
        }
    }

    #[test]
    fn a_greeting_tracks_the_owner_on_either_side_without_stepping() {
        for (kind, leash) in [(DOG, 1.21), (CAT, 0.95), (GOAT, 1.28)] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                for heading in [0., PI * 0.5, PI, -PI * 0.46] {
                    for side in [-1., 1.] {
                        let mut animal = Motion::new(breed, 0);
                        let mut alone = Motion::new(breed, 0);
                        let root = Root {
                            xy: glam::DVec2::new(39.97, 40.03),
                            heading,
                        };
                        let owner =
                            Vec2::from_angle(heading).rotate(Vec2::new(0.36, -side * leash));
                        let mut last = 0.;
                        let mut tracking = false;
                        let mut blink = false;
                        let mut lifted = 0.;
                        for frame in 1..=fps * 2 {
                            let time = frame as f32 * dt;
                            let at_heel = Stride {
                                owner: owner.extend(0.),
                                ..ground_stride(dt, 0., root)
                            };
                            let p = animal.sample(at_heel, |_| Some(0.));
                            let neutral = alone.sample(ground_stride(dt, 0., root), |_| Some(0.));
                            assert_eq!(p.contacts, neutral.contacts);
                            assert_eq!(p.landed, neutral.landed);
                            let [_, pitch, yaw, lid] = p.rows[2];
                            assert!((yaw - last).abs() <= 5.31 * dt);
                            last = yaw;
                            if (0.4..0.56).contains(&time) && yaw.abs() < 0.5 {
                                tracking |= p.rows[12][3] * side > 0.14;
                            }
                            if (0.8..1.31).contains(&time) {
                                assert!(side * yaw > 0.74 && p.face(breed)[2] * side > 0.02);
                                blink |= lid > 0.9;
                            }
                            if frame == fps {
                                let face = glam::Vec3::from(p.face(breed));
                                let front = glam::Vec3::from(p.landmark(breed, Vec2::X))
                                    - glam::Vec3::from(p.landmark(breed, Vec2::ZERO));
                                let target =
                                    glam::vec3(0.36, 1.56, side * leash) - face * breed.scale();
                                let aligned = front.dot(target.normalize());
                                // Goat eyes look out to the sides of the skull.
                                assert!(
                                    aligned > if kind == GOAT { 0.78 } else { 0.94 },
                                    "{kind} {aligned}"
                                );
                            }
                            if kind == GOAT {
                                if time <= 0.67 {
                                    lifted = pitch;
                                }
                                if (1. ..1.04).contains(&time) {
                                    assert!(pitch < lifted - 0.035);
                                }
                            }
                        }
                        assert!(tracking);
                        assert_eq!(blink, kind == CAT);
                        assert!(last.abs() < 0.46);
                    }
                }
            }
        }
    }

    #[test]
    fn a_greeting_does_not_compete_with_combat_or_turn_through_the_back() {
        use game_sim::mobpit::companion::STRIKE;
        for kind in [DOG, CAT, GOAT] {
            for (owner, near) in [
                (glam::vec3(-1.2, 0.08, 0.), false),
                (glam::vec3(0.2, 4., 0.), false),
                (glam::vec3(0.3, -1., 2.), false),
                (glam::vec3(0.4, 1., 0.), true),
            ] {
                let mut at_heel = Motion::new(Breed(kind), 0);
                let mut alone = Motion::new(Breed(kind), 0);
                for frame in 0..86 {
                    let mut step = ground_stride(1. / 60., 0., Root::default());
                    if frame >= 60 {
                        step.state = (STRIKE << 5) | (FLIGHT - (frame - 60) / 2);
                    }
                    let other = Stride { owner, ..step };
                    let p = at_heel.sample(other, |_| Some(0.));
                    let control = alone.sample(step, |_| Some(0.));
                    if !near {
                        assert_eq!(p.rows, control.rows);
                    }
                    if frame == 59 && near {
                        assert!(p.rows[2][2] < -0.75);
                    }
                    if frame >= 74 {
                        assert!(p.rows[2][2].abs() < 0.025);
                    }
                }
            }
        }
    }

    #[test]
    fn check_in_waits_for_the_shake_and_respects_reduced_motion() {
        for kind in [DOG, CAT, GOAT] {
            for reduced in [false, true] {
                let mut motion = Motion::new(Breed(kind), 0);
                for frame in 0..750 {
                    let step = Stride {
                        owner: glam::vec3(0.36, -1.1, 0.),
                        swimming: frame < 60,
                        reduced,
                        ..ground_stride(1. / 60., 0., Root::default())
                    };
                    let pose = motion.sample(step, |_| Some(0.));
                    let [bend, _, turn, _] = pose.rows[2];
                    if reduced {
                        assert_eq!(turn, 0.);
                        assert_eq!(pose.rows[12][3], 0.);
                    } else if frame < 150 {
                        assert!(turn < 0.55);
                    } else if frame == 210 {
                        assert!(turn > 0.76);
                    } else if kind == GOAT && frame == 540 {
                        assert!(bend < -1. && turn.abs() < 0.19);
                    }
                }
            }
        }
    }

    #[test]
    fn each_foot_leaves_one_print_per_landing() {
        for kind in [CAT, DOG, GOAT] {
            for hz in [30, 60, 120] {
                let mut animal = Motion::new(Breed(kind), 43);
                let mut at = Root::default();
                let dt = 1. / hz as f32;
                let mut steps = [0; 4];
                let mut airborne = [false; 4];
                for i in 0..hz * 3 {
                    at.xy.x += f64::from(1.83 * dt);
                    let pose = animal.sample(ground_stride(dt, 1.83, at), |_| Some(0.));
                    for (j, [_, _, _, load]) in pose.contacts.into_iter().enumerate() {
                        if pose.landed[j] {
                            assert!(i > 0 && airborne[j] && load > 0.99);
                            airborne[j] = false;
                            steps[j] += 1;
                        }
                        if airborne[j] {
                            assert!(load < 0.999, "missed landing on foot {j}");
                        }
                        airborne[j] |= i > 0 && load < 0.89;
                    }
                }
                assert!(
                    steps.iter().all(|&n| (3..=15).contains(&n)),
                    "{kind} at {hz} Hz: {steps:?}"
                );
                // A recall across the map and swimming are not landings.
                at.xy.y += 40.;
                let wade = ground_stride(dt, 0., at);
                assert!(!animal.sample(wade, |_| Some(0.)).landed.contains(&true));
                for _ in 0..hz {
                    let swim = Stride {
                        swimming: true,
                        ..ground_stride(dt, 1.83, at)
                    };
                    assert!(!animal.sample(swim, |_| None).landed.contains(&true));
                }
            }
        }
    }

    #[test]
    fn panting_pauses_at_rest_and_stops_in_water() {
        let mut dog = Motion::new(Breed(DOG), 71);
        let mut closed = false;
        let mut resumed = false;
        let mut last = 0.;
        let stride = || ground_stride(1. / 60., 0., Root::default());
        for i in 0..(60 * 14) {
            let pose = dog.sample(stride(), |_| Some(0.));
            let angle = pose.rows[3][2];
            if i > 0 {
                assert!((angle - last).abs() < 0.022);
            }
            if pose.rows[1][3] > 0.94 {
                closed |= angle < 0.005;
                resumed |= closed && angle > 0.095;
            }
            last = angle;
        }
        assert!(closed && resumed);
        for _ in 0..60 {
            last = dog
                .sample(
                    Stride {
                        swimming: true,
                        ..stride()
                    },
                    |_| Some(0.),
                )
                .rows[3][2];
        }
        assert!(last < 0.005);
    }

    #[test]
    fn paddling_alternates_even_at_speed_and_recovers_above_the_power_stroke() {
        for kind in [CAT, DOG, GOAT] {
            for fps in [30, 60, 120] {
                for speed in [0., 2., 7.] {
                    let mut animal = Motion::new(Breed(kind), 29);
                    let dt = 1. / fps as f32;
                    let mut last = [0.; 4];
                    let mut stroke = [0.; 4];
                    for i in 0..(3 * fps) {
                        let root = Root {
                            xy: glam::DVec2::new(
                                f64::from(i) * f64::from(speed) / f64::from(fps),
                                0.,
                            ),
                            heading: 0.,
                        };
                        let pose = animal.sample(
                            Stride {
                                swimming: true,
                                ..ground_stride(dt, speed, root)
                            },
                            |_| None,
                        );
                        check_legs(&pose, animal.breed);
                        let mut drives = [0.; 4];
                        for paw in 0..4 {
                            // Measure reach before the wrist flexes at reversal.
                            let x = pose.contacts[paw][0];
                            let y = pose.rows[5 + 2 * paw][3];
                            drives[paw] = x - last[paw];
                            last[paw] = x;
                            if i > 0 {
                                // Positive horizontal travel must be higher on
                                // average than the backward part of the loop.
                                stroke[paw] += (y - 0.18) * drives[paw];
                            }
                        }
                        if i > 0 {
                            for pair in drives.as_chunks::<2>().0 {
                                assert!(
                                    pair[0] * pair[1] < 1e-7,
                                    "{kind} {fps} {speed} {drives:?}"
                                );
                            }
                        }
                    }
                    assert!(
                        stroke.into_iter().all(|area| area > 0.08),
                        "{kind} {fps} {speed} {stroke:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn first_sight_in_water_and_a_smooth_return_to_shore() {
        for kind in [CAT, DOG, GOAT] {
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut animal = Motion::new(Breed(kind), 11);
                let start = Stride {
                    swimming: true,
                    ..ground_stride(0., 2., Root::default())
                };
                let pose = animal.sample(start, |_| None);
                assert_eq!(pose.rows[1][2], 1024.);
                assert_eq!(pose.rows[3][3], 0.5);
                let mut blend = 1.;
                for _ in 0..fps {
                    let on_land = Stride {
                        guarding: kind == DOG,
                        ..ground_stride(dt, 2., Root::default())
                    };
                    let pose = animal.sample(on_land, |_| Some(0.));
                    let packed = pose.rows[1][2];
                    let now = packed.floor() / 1024.;
                    assert!(now <= blend && blend - now < 10. * dt);
                    assert!((0.0..=0.29).contains(&packed.fract()));
                    assert_eq!(pose.rows[3][3].floor(), f32::from(kind == DOG));
                    assert!((0.45..0.50).contains(&pose.rows[3][3].fract()));
                    blend = now;
                }
                assert_eq!(blend, 0.);
            }
        }
    }

    #[test]
    fn shake_off_sends_the_same_drops_to_either_side_at_every_frame_rate() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            let mut reference = None;
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut motion = Motion::new(breed, 41);
                let step = || ground_stride(dt, 0., Root::default());
                let water = Stride {
                    swimming: true,
                    ..step()
                };
                motion.sample(water, |_| None);
                let mut drops = Vec::new();
                let mut sides = [0; 2];
                for i in 1..=2 * fps {
                    let pose = motion.sample(step(), |_| Some(0.));
                    let spray = pose.spray;
                    let turned = spray.drops(breed, 41, PI * 0.5);
                    for (a, b) in spray.drops(breed, 41, 0.).zip(turned) {
                        let time = i as f32 * dt + a.born;
                        assert!((0.62..1.49).contains(&time));
                        assert!((-dt - 1e-5..=1e-5).contains(&a.born));
                        assert!(a.position[1] * a.velocity[2] > 0.);
                        assert!((a.position[0] - b.position[1]).abs() < 1e-6);
                        assert!((a.velocity[2] + b.velocity[0]).abs() < 1e-6);
                        assert!(a.height > 0. && a.radius > 0.);
                        if kind == DOG {
                            assert!(pose.rows[3][2] < 0.01);
                        }
                        drops.push((time, a.position, a.velocity, a.radius));
                        sides[usize::from(a.position[1] > 0.)] += 1;
                    }
                    let frozen =
                        motion.sample(ground_stride(0., 0., Root::default()), |_| Some(0.));
                    assert_eq!(frozen.spray.drops(breed, 41, 0.).count(), 0);
                }
                assert!(sides.into_iter().all(|n| n >= 20));
                let expected = reference.get_or_insert_with(|| drops.clone());
                assert_eq!(drops.len(), expected.len());
                for (a, b) in drops.iter().zip(expected) {
                    assert!((a.0 - b.0).abs() < 1e-5);
                    assert_eq!((a.1, a.2, a.3), (b.1, b.2, b.3));
                }
            }
        }
    }

    #[test]
    fn a_swimming_dog_takes_a_gradual_first_breath_on_land() {
        for hz in [30, 60, 120] {
            let mut dog = Motion::new(Breed(DOG), 11);
            let dt = 1. / hz as f32;
            let stride = |swimming| Stride {
                swimming,
                ..ground_stride(dt, 3.8, Root::default())
            };
            let mut previous = dog.sample(stride(true), |_| None).rows[3][2];
            assert_eq!(previous, 0.);
            for _ in 0..hz / 2 {
                let open = dog.sample(stride(false), |_| Some(0.)).rows[3][2];
                assert!(open - previous <= 0.37 * dt);
                previous = open;
            }
            assert!(previous > 0.08);
        }
    }

    /// Reconstruct the centre of the pad as the vertex shader does.
    /// Every link has to retain its rest length through the full gait.
    fn check_legs(pose: &Pose, breed: Breed) {
        for (i, &[contact, _, _, load]) in pose.contacts.iter().enumerate() {
            let [hip, elbow, hock, toe] = breed.leg(i >= 2);
            let [ax, ay, bx, by] = pose.rows[4 + i * 2];
            let [x, y, px, py] = pose.rows[5 + i * 2];
            let [_, forward, side, _] = pose.rows[12 + i];
            let c = (1. + forward * forward + side * side).sqrt().recip();
            let centre = [px - toe[1] * forward * c, py - toe[1] * (1. - c)];
            assert!(ay > y, "wrist above shoulder on limb {i}");
            assert!((len([ax, ay], [bx, by]) - len(hip, elbow)).abs() < 2e-6);
            assert!((len([bx, by], [x, y]) - len(elbow, hock)).abs() < 2e-6);
            assert!((len([x, y], centre) - len(hock, toe)).abs() < 2e-6);
            if load >= 0.98 {
                assert!((px + 0.014 - contact).abs() < 2e-6);
            }
        }
    }

    #[test]
    fn sitting_and_standing_step_each_hind_paw_in_turn() {
        for kind in [DOG, CAT] {
            for fps in [30, 60, 120] {
                let breed = Breed(kind);
                let mut motion = Motion::new(breed, 9);
                let mut last = [None; 4];
                let mut worst = 0f32;
                let mut swings = [0; 4];
                let mut airborne = [false; 4];
                let mut off = 0;
                let mut tucked = false;
                for _ in 0..15 * fps {
                    let pose = motion.sample(
                        Stride {
                            dt: 1. / fps as f32,
                            speed: 0.,
                            level: 1,
                            state: 0,
                            guarding: false,
                            swimming: false,
                            descent: 0.,
                            exposure: wet::Exposure::default(),
                            reduced: false,
                            owner: glam::Vec3::ZERO,
                            root: Root::default(),
                        },
                        |at| Some(at.x * 0.066 + at.y * 0.035),
                    );
                    check_legs(&pose, breed);
                    let mut lifted = 0;
                    for (i, [x, h, z, load]) in pose.contacts.into_iter().enumerate() {
                        let position = glam::vec3(x, h, z);
                        if load >= 0.98 {
                            if let Some(previous) = last[i] {
                                worst = worst.max(position.distance(previous) * breed.scale());
                            }
                            last[i] = Some(position);
                        } else {
                            last[i] = None;
                        }
                        let up = load < 0.65;
                        swings[i] += u32::from(up && !airborne[i]);
                        airborne[i] = up;
                        lifted += u32::from(up);
                    }
                    off = off.max(lifted);
                    if pose.rows[1][3] == 1. {
                        tucked = true;
                        let height = if kind == CAT { 0.241 } else { 0.322 };
                        // The ground slopes down behind the tucked feet.
                        let ground = -0.153 * 0.066;
                        assert!((pose.rows[1][1] + height - ground).abs() < 0.001);
                        for pad in &pose.contacts[2..] {
                            assert!(pad[0].abs() < 0.042 && pad[3] > 0.99);
                        }
                    }
                }
                assert!(tucked && motion.sit == 0.);
                assert!(worst < 0.001, "{kind} {fps}Hz slid {worst} m");
                assert_eq!(swings, [0, 0, 2, 2]);
                assert_eq!(off, 1);
            }
        }
    }

    #[test]
    fn walking_out_of_a_sit_releases_each_pad_before_it_moves() {
        for kind in [DOG, CAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                for delay in [0.21, 0.55, 1.2] {
                    let mut motion = Motion::new(breed, 11);
                    motion.rest = if kind == DOG { 3.8 } else { 2.5 };
                    let mut root = Root::default();
                    let mut last = [None; 4];
                    let mut worst = 0f32;
                    let mut nearest = 1f32;
                    let mut swing_speed = 0f32;
                    for frame in 0..fps * 3 {
                        let t = frame as f32 * dt - delay - 0.1;
                        let speed = (t * 23.).clamp(0., 4.4);
                        root.xy.x += f64::from(dt * speed);
                        let pose = motion.sample(ground_stride(dt, speed, root), |_| Some(0.));
                        for i in 0..2 {
                            nearest = nearest.min(pose.contacts[i][0] - pose.contacts[i + 2][0]);
                        }
                        for (i, [x, _, z, load]) in pose.contacts.into_iter().enumerate() {
                            let position = Vec2::new(x, z) * breed.scale() + root.xy.as_vec2();
                            if let Some((previous, weight)) = last[i] {
                                let delta = position.distance(previous);
                                if weight >= 0.98 && load >= 0.98 {
                                    worst = worst.max(delta);
                                }
                                if (0. ..0.27).contains(&t) {
                                    swing_speed = swing_speed.max(delta / dt);
                                }
                            }
                            last[i] = Some((position, load));
                        }
                    }
                    // Peak swing may exceed running speed, but the first
                    // stride mustn't teleport a foot between two poses.
                    assert!(
                        nearest > 0.13 && worst < 0.001 && swing_speed < 12.5,
                        "{kind}, {fps}, {delay}: clearance {nearest}, slip {worst}, peak {swing_speed} m/s"
                    );
                }
            }
        }
    }

    #[test]
    fn a_climb_rotates_the_shoulders_and_pelvis_without_stretching_the_back() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            let neck = Vec2::from(breed.head_bind()[0]);
            let [x, y, _, _] = breed.tail()[0];
            let tail = Vec2::new(x, y);
            let length = neck.distance(tail);
            for rise in [-0.27, -0.18, 0., 0.18, 0.27] {
                let back = Back::new(breed, rise, 0., 0.);
                let high = neck + back.shift(neck, true) + rise * Vec2::Y;
                let low = tail + back.shift(tail, false);
                assert!((high.distance(low) - length).abs() < 1e-6);
                assert!((high.y - low.y - (neck.y - tail.y)) * rise >= 0.);
                if rise == 0. {
                    assert_eq!(high, neck);
                    assert_eq!(low, tail);
                }
            }
            // Sitting has its own shorter, rounded spine.
            let seated = Back::new(breed, 0., -0.321, 1.);
            assert_eq!(seated.shift(neck, true), Vec2::ZERO);
            assert_eq!(seated.shift(tail, false), Vec2::ZERO);
        }
    }

    #[test]
    fn a_steep_bank_moves_the_feet_farther_than_the_spine() {
        for kind in [DOG, CAT, GOAT] {
            let mut m = Motion::new(Breed(kind), 17);
            let pose = m.sample(
                Stride {
                    dt: 1. / 30.,
                    speed: 0.,
                    level: 1,
                    state: 0,
                    guarding: true,
                    swimming: false,
                    descent: 0.,
                    exposure: wet::Exposure {
                        rain: 1.,
                        depth: 0.,
                    },
                    reduced: true,
                    owner: glam::Vec3::ZERO,
                    root: Root::default(),
                },
                |p| Some(if p.x > 0. { 0.209 } else { -0.227 }),
            );
            check_legs(&pose, m.breed);
            let [front, rear, _, _] = pose.rows[1];
            assert!((front - rear).abs() <= 0.232);
            for (i, contact) in pose.contacts.iter().enumerate() {
                let floor = if i < 2 { 0.209 } else { -0.227 };
                let rest = m.breed.leg(i >= 2)[3][1];
                assert!((contact[1] - floor).abs() < 1e-6);
                assert!((pose.rows[5 + 2 * i][3] - rest - floor).abs() < 1e-6);
            }
            assert!((1.0..1.5).contains(&pose.rows[3][3]));
        }
    }

    #[test]
    fn a_drop_tucks_the_hind_legs_then_releases_footprints_on_landing() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let mut motion = Motion::new(breed, 11);
                let dt = 1. / fps as f32;
                let mut events = 0;
                for i in 0..fps {
                    let t = i as f32 * dt;
                    let root = Root {
                        xy: glam::DVec2::X * f64::from(4.5 * t),
                        ..Root::default()
                    };
                    let mut stride = ground_stride(dt, 4.5, root);
                    let fall = t - 0.25;
                    if fall >= 0. {
                        stride.descent = (0.72 + 0.82 * fall
                            - 0.5 * game_sim::mobpit::GRAVITY * fall * fall)
                            .max(0.);
                    }
                    let gap = stride.descent;
                    let pose = motion.sample(stride, |_| Some(-gap / breed.scale()));
                    check_legs(&pose, breed);
                    if gap > 0. {
                        assert!(pose.contacts.iter().all(|p| p[3] == 0.));
                        assert!(!pose.landed.contains(&true));
                        if gap > 0.42 {
                            assert!(pose.rows[9][3] > pose.rows[5][3]);
                        }
                    } else if fall > 0. {
                        for (j, mark) in pose.landed.iter().enumerate() {
                            if *mark {
                                assert!(pose.contacts[j][3] > 0.99);
                                events += 1;
                            }
                        }
                    }
                }
                assert!(events >= 4);
            }
        }
    }

    #[test]
    fn a_running_paw_folds_over_a_shelf_without_inverting_the_leg() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                for direction in [-1., 1.] {
                    let mut motion = Motion::new(breed, 13);
                    let mut highest = 0f32;
                    for i in 0..fps {
                        let t = i as f32 * dt;
                        let root = Root {
                            xy: glam::DVec2::X * f64::from(4.7 * t),
                            ..Root::default()
                        };
                        let pose = motion.sample(ground_stride(dt, 4.7, root), |p| {
                            // One side of the path rises before the other.
                            let ahead = 4.7 * (t - 0.5) / breed.scale() + p.x + 1.14 * p.y;
                            Some((direction * ahead * 0.72).clamp(-0.12, 0.32))
                        });
                        check_legs(&pose, breed);
                        for (i, [_, h, _, _]) in pose.contacts.iter().copied().enumerate() {
                            let toe = breed.leg(i >= 2)[3][1];
                            let arc = pose.rows[5 + 2 * i][3] - toe - h;
                            assert!(arc >= -1e-6);
                            highest = highest.max(arc);
                        }
                    }
                    assert!(highest > 0.12);
                }
            }
        }
    }

    #[test]
    fn goat_grazes_just_above_the_grass_on_a_grade() {
        let breed = Breed(GOAT);
        let skull = Vec2::from(breed.head_bind()[1]);
        for grade in [-0.17, 0., 0.22] {
            let mut m = Motion::new(breed, 91);
            let height = |p: Vec2| grade * (p.x - 0.22) + p.y * 0.055;
            for tick in 0..480 {
                let pose = m.sample(
                    Stride {
                        dt: 1. / 60.,
                        speed: 0.,
                        level: 1,
                        state: 0,
                        guarding: false,
                        swimming: false,
                        descent: 0.,
                        exposure: wet::Exposure::default(),
                        reduced: false,
                        owner: glam::Vec3::ZERO,
                        root: Root {
                            xy: glam::DVec2::ZERO,
                            heading: 0.,
                        },
                    },
                    |p| Some(height(p)),
                );
                let [x, y, z] = pose.landmark(breed, GOAT_NOSE - skull);
                let gap = y - height(Vec2::new(x, z));
                assert!(
                    gap > 0.02,
                    "grade={grade} tick={tick}: muzzle inside floor at {gap}"
                );
                if tick > 310 {
                    assert!(
                        gap < 0.146,
                        "grade={grade} tick={tick}: muzzle {gap} above pasture"
                    );
                }
            }
        }
    }

    #[test]
    fn sprint_and_braking_do_not_cross_the_paws_or_drag_a_landing() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut motion = Motion::new(breed, 7);
                let mut root = Root::default();
                let mut last = [None; 4];
                let mut contact_frames = [0; 4];
                let mut worst: f64 = 0.;
                let mut when = (0, 0);
                let mut clearance = f32::MAX;
                let mut airborne = 0;
                for frame in 0..fps * 7 {
                    let t = frame as f32 * dt;
                    let speed = 4.4 * ease(0., 0.68, t) * ease(5.4, 4.88, t)
                        + 2.28 * ease(1.87, 2.22, t) * ease(3.13, 2.74, t);
                    root.heading = 0.77 * ease(1.93, 2.46, t) - 1.42 * ease(3.26, 4.08, t);
                    let axis = Vec2::from_angle(root.heading);
                    root.xy += (axis * speed * dt).as_dvec2();
                    let pose = motion.sample(ground_stride(dt, speed, root), |_| Some(0.));
                    for i in 0..2 {
                        clearance = clearance.min(pose.contacts[i][0] - pose.contacts[i + 2][0]);
                    }
                    let mut grounded = false;
                    for (i, [x, _, z, load]) in pose.contacts.into_iter().enumerate() {
                        let world = root.xy
                            + (axis.rotate(Vec2::new(x - 0.014, -z)) * breed.scale()).as_dvec2();
                        if load >= 0.98 {
                            if let Some(prev) = last[i] {
                                if world.distance(prev) > worst {
                                    worst = world.distance(prev);
                                    when = (frame, i);
                                }
                            }
                            last[i] = Some(world);
                            grounded = true;
                            if speed > 3. {
                                contact_frames[i] += 1;
                            }
                        } else {
                            last[i] = None;
                        }
                    }
                    if !grounded {
                        airborne += 1;
                    }
                }
                assert!(clearance >= 0.134, "{kind} {fps}: clearance {clearance}");
                assert!(worst < 0.001, "{kind} {fps}: slipped {worst} m at {when:?}");
                // Enforce contact time too, to catch a foot hanging in
                // the air throughout stance even when slip looks good.
                assert!(
                    contact_frames.into_iter().all(|n| n >= fps),
                    "{kind} {fps}: {contact_frames:?}"
                );
                assert!(
                    airborne < fps,
                    "{kind} {fps}: {airborne} frames with all four feet up"
                );
            }
        }
    }

    #[test]
    fn flat_stance_cancels_forward_translation_and_swings_clear() {
        for (length, stance) in [(0.79, 0.59), (1.3, 0.45), (1.72, 0.333)] {
            let start = pad(0., length, stance, 0.19);
            for i in 1..100 {
                let phase = i as f32 / 100.;
                let foot = pad(phase, length, stance, 0.19);
                if phase <= stance {
                    assert!((phase * length + foot[0] - start[0]).abs() < 1e-5);
                    assert!(foot[1] < 1e-5);
                } else {
                    assert!(foot[1] > 0.);
                }
            }
        }
    }

    #[test]
    fn full_strides_rest_and_swimming_keep_all_four_pads_above_support() {
        for kind in [DOG, CAT, GOAT] {
            let mut m = Motion::new(Breed(kind), 1);
            for (speed, water, action) in [
                (0., false, 0),
                (1.2, false, 0),
                (4.7, false, 0),
                (1.4, true, 0),
                (16., false, CHARGE),
                (7.2, false, POUNCE),
                (0., false, GUARD),
            ] {
                for frame in 0..240 {
                    let ground = if water { 0. } else { 0.024 };
                    let state = if action == 0 {
                        0
                    } else {
                        (action << 5) | (FLIGHT - frame % FLIGHT)
                    };
                    let pose = m.sample(
                        Stride {
                            dt: 1. / 30.,
                            speed,
                            level: 2,
                            state,
                            guarding: action == GUARD,
                            swimming: water,
                            descent: 0.,
                            exposure: wet::Exposure::default(),
                            reduced: false,
                            owner: glam::Vec3::ZERO,
                            root: Root {
                                xy: glam::DVec2::new(f64::from(frame) * f64::from(speed) / 30., 0.),
                                heading: 0.,
                            },
                        },
                        |_| Some(ground),
                    );
                    assert!(pose.rows.iter().flatten().all(|v| v.is_finite()));
                    check_legs(&pose, m.breed);
                    assert!((0.0..=1.).contains(&pose.progress));
                    if state & 31 == FLIGHT / 2 {
                        assert_eq!(pose.progress, 0.5);
                    }
                    let [eye, height, yaw] = pose.face(m.breed);
                    assert!(eye > 0.08 && height > 0.01 && yaw.abs() < 0.12);
                    for (i, contact) in pose.contacts.iter().enumerate() {
                        let h = contact[1];
                        let rest = m.breed.leg(i >= 2)[3][1];
                        assert!(pose.rows[5 + i * 2][3] + 1e-5 >= h + rest);
                    }
                }
            }
        }
    }
    #[test]
    fn attack_feet_land_and_hold_through_the_impact_and_pivot() {
        use game_sim::mobpit::companion::STRIKE;
        for (kind, action) in [
            (DOG, STRIKE),
            (GOAT, STRIKE),
            (GOAT, CHARGE),
            (CAT, STRIKE),
            (CAT, POUNCE),
        ] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut motion = Motion::new(breed, 3);
                let mut last = [None; 4];
                let mut landed = [false; 4];
                let mut points = 0;
                for frame in 0..fps {
                    let tick = frame * 30 / fps;
                    let t = frame as f32 * dt;
                    let state = (action << 5) | (FLIGHT - tick as u8);
                    let turn = 8. * (t - 0.6).clamp(0., 0.35);
                    // Stop on the hit at half a second and turn
                    // toward the owner as the attack winds down.
                    let speed = if tick < 15 { 6.2 } else { 0. };
                    let root = Root {
                        heading: turn + 0.4 * t.min(0.5),
                        xy: Vec2::new(6.2, 0.57).as_dvec2() * f64::from(t.min(0.5)),
                    };
                    let p = motion.sample(
                        Stride {
                            state,
                            ..ground_stride(dt, speed, root)
                        },
                        |_| Some(0.),
                    );
                    for (i, [x, _, z, w]) in p.contacts.into_iter().enumerate() {
                        let local = Vec2::new(x - 0.014, -z);
                        let pos = root.xy
                            + (Vec2::from_angle(root.heading).rotate(local) * breed.scale())
                                .as_dvec2();
                        if w >= 0.98 {
                            if frame == fps / 2 {
                                landed[i] = true;
                            }
                            if let Some(prev) = last[i] {
                                assert!(
                                    pos.distance(prev) < 0.001,
                                    "foot {i} slid on frame {frame} ({kind}, {action}, {fps} Hz)"
                                );
                                points += 1;
                            }
                            last[i] = Some(pos);
                        } else {
                            last[i] = None;
                        }
                    }
                }
                assert!(points > fps / 3, "too few loaded frames");
                match (kind, action) {
                    (CAT, POUNCE) => assert_eq!(landed, [true, true, false, false]),
                    (CAT, STRIKE) => assert!(!landed[0] && landed[2] && landed[3]),
                    _ => assert_eq!(landed, [true; 4]),
                }
            }
        }
    }
    #[test]
    fn turning_in_place_and_stepping_sideways_keep_the_stance_under_the_body() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                for (turn, side, back) in [
                    (9., 0., 0.),
                    (7.8, 0., 0.),
                    (-6., 0., 0.),
                    (0., 1.1, 0.),
                    (0., -1.4, 0.),
                    (0., 0., -1.1),
                ] {
                    let mut motion = Motion::new(breed, 7);
                    let mut previous = [None; 4];
                    let mut worst = 0f64;
                    let mut reach = 0f32;
                    let mut both = 0;
                    let mut down = [0; 4];
                    for frame in 0..fps {
                        let t = frame as f32 * dt;
                        let root = Root {
                            heading: t * turn,
                            xy: Vec2::new(back * t, side * t).as_dvec2(),
                        };
                        let axis = Vec2::from_angle(root.heading);
                        let p = motion
                            .sample(ground_stride(dt, side.abs() + back.abs(), root), |_| {
                                Some(0.)
                            });
                        let mut planted = 0;
                        for (i, [x, _, z, w]) in p.contacts.into_iter().enumerate() {
                            let local = Vec2::new(x - 0.014, -z);
                            let at = root.xy + (axis.rotate(local) * breed.scale()).as_dvec2();
                            if turn != 0. || side != 0. {
                                reach = reach.max((local.x - breed.leg(i >= 2)[3][0]).abs());
                            }
                            if w >= 0.98 {
                                planted += 1;
                                down[i] += 1;
                                if let Some(last) = previous[i] {
                                    worst = worst.max(at.distance(last));
                                }
                                previous[i] = Some(at);
                            } else {
                                previous[i] = None;
                            }
                        }
                        if planted >= 2 {
                            both += 1;
                        }
                    }
                    let case = (kind, fps, turn, side, back);
                    assert!(worst < 0.001, "{case:?} slipped {worst} m");
                    assert!(reach < 0.15, "{case:?} reached {reach} m forward");
                    assert!(
                        both * 10 >= 6 * fps,
                        "{case:?} balanced for only {both} frames"
                    );
                    assert!(
                        down.iter().all(|&n| n * 4 >= fps),
                        "{case:?} stance {down:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn planted_pads_hold_the_trail_through_turns_and_changes_of_speed() {
        for kind in [DOG, CAT, GOAT] {
            let breed = Breed(kind);
            for fps in [30, 60, 120] {
                let dt = 1. / fps as f32;
                let mut motion = Motion::new(breed, kind);
                let mut root = Root::default();
                let mut last = [None; 4];
                let mut slips = Vec::new();
                for frame in 0..fps * 8 {
                    let t = frame as f32 * dt;
                    let speed = (1.06 + 0.48 * (t * 1.83).sin()) * ease(7.15, 6.55, t);
                    root.heading = (t * 0.74).sin() * 0.38;
                    let axis = Vec2::from_angle(root.heading);
                    root.xy += (axis * dt * speed).as_dvec2();
                    let pose = motion.sample(ground_stride(dt, speed, root), |at| {
                        Some(0.22 * at.x + 0.13 * at.y)
                    });
                    for (i, contact) in pose.contacts.into_iter().enumerate() {
                        let [x, y, z, load] = contact;
                        let foot = Vec2::new(x - 0.014, -z);
                        let at = (axis.rotate(foot) * breed.scale()).as_dvec2() + root.xy;
                        if load == 1. {
                            assert!((y - (0.22 * foot.x - 0.13 * foot.y)).abs() < 1e-5);
                            assert!((pose.rows[12 + i][1] - 0.22).abs() < 1e-5);
                            if let Some(prev) = last[i] {
                                slips.push(at.distance(prev));
                            }
                            last[i] = Some(at);
                        } else {
                            last[i] = None;
                        }
                    }
                }
                slips.sort_by(f64::total_cmp);
                assert!(
                    slips.len() > fps as usize * 12,
                    "{kind} {fps} total {}",
                    slips.len()
                );
                let worst = slips[slips.len() - 1];
                let p95 = slips[slips.len() * 95 / 100];
                assert!(
                    p95 < 0.0001 && worst < 0.001,
                    "kind {kind} at {fps} fps, stance slip p95={p95:.6} worst={worst:.6}"
                );
            }
        }
    }
}
