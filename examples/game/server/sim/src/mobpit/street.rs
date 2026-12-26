//! Coppercross road users. The authority and local predictor integrate the
//! same wheelbase, grip and braking model. No camera direction enters it.
//! Parking belongs to a room. In transit a vehicle belongs to its player,
//! including in the signed handoff. Only changes to parked positions need
//! to cross the wire in addition to the driver's ordinary predicted row.

use super::{
    canonicalize, city, grid, living, PitInput, PitRoomContext, PitState, RoomMovement, LAYER_PIECE,
};
use crate::arena::{DT, HALF};
use distributed_game::collide::{Collider, Colliders};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub const WHEELS: u8 = 5;
pub const KERB: f32 = 3.06;
pub const STOP: f32 = 0.65;
const LAST: u8 = 250;
const PER_BLOCK: u8 = 10;
const ROW: usize = 7;
const FORMAT: u8 = 1;
const MAX_YAW_RATE: f32 = 2.05;

/// Stable within one 25-block district. Several car bodies can share the
/// same handling without losing their paint or identity on a crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Car,
    Truck,
    Motorcycle,
    Bicycle,
    Moped,
    Skateboard,
    Skates,
}

#[derive(Debug, Clone, Copy)]
pub struct Chassis {
    pub half: f32,
    pub width: f32, // half width, to the outside of the tyre/body
    pub height: f32,
    pub axles: f32,
    pub lock: f32,
    pub speed: f32,
    reverse: f32,
    pull: f32,
    brakes: f32,
    grip: f32,
    drag: f32,
    response: f32,
}

impl Kind {
    pub fn chassis(self) -> Chassis {
        // metres, radians, m/s and m/s². The block spacing and 16 m/s
        // velocity codec put the fastest machine just below 57 km/h.
        let [length, width, height, axles, lock, speed, reverse, pull, brakes, grip, drag, response] =
            match self {
                Self::Car => [
                    4.28, 1.78, 1.48, 2.58, 0.66, 14.9, 4.7, 4.7, 8.5, 8.2, 0.27, 3.7,
                ],
                Self::Truck => [
                    5.74, 1.92, 2.77, 3.44, 0.63, 11.8, 3.4, 2.6, 5.5, 6.1, 0.32, 2.6,
                ],
                Self::Motorcycle => [
                    2.12, 0.74, 1.18, 1.46, 0.55, 15.7, 1.3, 6.6, 8.0, 8.8, 0.31, 5.3,
                ],
                Self::Bicycle => [
                    1.80, 0.63, 1.10, 1.09, 0.64, 8.5, 1.2, 2.2, 5.3, 5.3, 0.12, 5.6,
                ],
                Self::Moped => [
                    1.78, 0.69, 1.16, 1.23, 0.62, 10.6, 1.4, 3.2, 6.4, 6.5, 0.24, 4.8,
                ],
                Self::Skateboard => [
                    0.82, 0.50, 0.14, 0.49, 0.22, 6.5, 2.6, 2.0, 3.8, 4.2, 0.26, 3.3,
                ],
                Self::Skates => [
                    0.64, 0.54, 0.37, 0.30, 0.24, 7.8, 4.0, 2.7, 4.3, 5.2, 0.17, 4.6,
                ],
            };
        Chassis {
            half: length * 0.5,
            width: width * 0.5,
            height,
            axles,
            lock,
            speed,
            reverse,
            pull,
            brakes,
            grip,
            drag,
            response,
        }
    }

    pub fn enclosed(self) -> bool {
        matches!(self, Self::Car | Self::Truck)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Car => "Car",
            Self::Truck => "Truck",
            Self::Motorcycle => "Motorcycle",
            Self::Bicycle => "Bicycle",
            Self::Moped => "Moped",
            Self::Skateboard => "Skateboard",
            Self::Skates => "Inline skates",
        }
    }
}

/// One word replicated with the player. 8 bits of district id (0 = on foot),
/// 14 of absolute heading, 7 of steering, then brake, push and skid lights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drive(pub u32);

impl Drive {
    pub fn new(id: u8, yaw: f32, steer: f32) -> Self {
        let rudder = (steer.clamp(-1., 1.) * 63.).round() as i8 as u8 & 127;
        Self(u32::from(id) | u32::from(rudder) << 22).with_yaw(yaw)
    }
    fn with_yaw(self, yaw: f32) -> Self {
        let turn = (yaw * (16384. / TAU)).round() as i32 as u32 & 16383;
        Self((self.0 & !(16383 << 8)) | turn << 8)
    }
    pub fn id(self) -> u8 {
        self.0 as u8
    }
    pub fn kind(self) -> Option<Kind> {
        (1..=LAST)
            .contains(&self.id())
            .then(|| match (self.id() - 1) % PER_BLOCK {
                1 | 8 => Kind::Truck,
                2 => Kind::Motorcycle,
                3 => Kind::Bicycle,
                4 => Kind::Moped,
                5 => Kind::Skateboard,
                6 => Kind::Skates,
                _ => Kind::Car,
            })
    }
    pub fn yaw(self) -> f32 {
        ((self.0 << 10) as i32 >> 18) as f32 * (TAU / 16384.)
    }
    pub fn steer(self) -> f32 {
        ((self.0 << 3) as i32 >> 25) as f32 / 63.
    }
    pub fn braking(self) -> bool {
        self.0 & (1 << 29) != 0
    }
    pub fn power(self) -> bool {
        self.0 & (1 << 30) != 0
    }
    pub fn skid(self) -> bool {
        self.0 & (1 << 31) != 0
    }
    pub fn axis(self) -> [f32; 2] {
        [libm::cosf(self.yaw()), libm::sinf(self.yaw())]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vehicle {
    pub drive: Drive,
    pub x: f32,
    pub y: f32,
}

impl Vehicle {
    pub fn of(state: PitState) -> Option<Self> {
        let drive = Drive(state.drive);
        drive.kind().map(|_| Self {
            drive,
            x: state.x,
            y: state.y,
        })
    }

    pub fn point(self, forward: f32, left: f32) -> [f32; 2] {
        let [u, v] = self.drive.axis();
        [
            self.x + forward * u - left * v,
            self.y + forward * v + left * u,
        ]
    }

    fn nearest(self, x: f32, y: f32) -> f32 {
        let s = self.drive.kind().unwrap().chassis();
        let [dx, dy] = [x - self.x, y - self.y];
        let [u, v] = self.drive.axis();
        let along = ((dx * u + dy * v).abs() - s.half + s.width).max(0.);
        (length(along, dx * v - dy * u) - s.width).max(0.)
    }

    // The same rounded footprints are used by tyres, walkers and rays.
    fn probes(self, shape: Chassis) -> impl Iterator<Item = [f32; 2]> {
        let n = ((shape.half - shape.width) * 2. / shape.width)
            .ceil()
            .max(1.) as u32;
        let [u, v] = self.drive.axis();
        (0..=n).map(move |i| {
            let s = (i as f32 * 2. / n as f32 - 1.) * (shape.half - shape.width);
            [self.x + u * s, self.y + v * s]
        })
    }

    /// Keep a parked body in a single room. Straddling a streaming seam
    /// would leave the next room without the other half of the collider.
    pub fn can_park(self) -> bool {
        let Some(kind) = self.drive.kind() else {
            return false;
        };
        let shape = kind.chassis();
        let margin = HALF - shape.width - 0.2;
        self.probes(shape)
            .all(|[x, y]| x.abs().max(y.abs()) < margin)
    }

    /// A handoff transfers the driver's centre. The front axle can already
    /// be inside a vehicle that only the receiving room knew about. Reject
    /// every new contact, but let that driver back away from an existing one.
    /// This rule also applies when the obstruction is another player.
    pub fn blocked_by(self, from: Option<Self>, other: Self) -> bool {
        if !self.overlaps(other) {
            return false;
        }
        let Some(start) = from else {
            return true;
        };
        let distance_sq = |v: Self| (v.x - other.x).powi(2) + (v.y - other.y).powi(2);
        distance_sq(self) <= distance_sq(start) || !start.overlaps(other)
    }

    pub fn overlaps(self, other: Self) -> bool {
        let shape = self.drive.kind().unwrap().chassis();
        if (self.x - other.x).abs().max((self.y - other.y).abs()) > shape.half + 3. {
            return false;
        }
        self.probes(shape)
            .any(|[x, y]| other.nearest(x, y) < shape.width)
    }
}

/// Street fittings with solid bases in plan coordinates. The four corners
/// are outside the traffic envelope. A clear strip remains for pedestrians.
#[derive(Clone, Copy)]
pub enum Fitting {
    Light,
    Stop,
    Hydrant,
    Bin,
}

pub const FITTINGS: [(Fitting, f32, f32, f32, f32); 6] = [
    (Fitting::Light, 3.54, 3.54, 0.137, 3.9),
    (Fitting::Light, -3.54, -3.54, 0.137, 3.9),
    (Fitting::Stop, -3.57, 3.54, 0.081, 2.43),
    (Fitting::Stop, 3.57, -3.54, 0.081, 2.43),
    (Fitting::Hydrant, -3.57, -6.25, 0.171, 0.76),
    (Fitting::Bin, 3.54, 17.43, 0.225, 0.87),
];

pub(super) fn fixtures(ground: &mut Colliders) {
    for (_, x, y, r, h) in FITTINGS {
        ground.push(Collider::cylinder([x, y], r, h).on_layers(LAYER_PIECE));
    }
}

/// Seeded parking bays in the curb lanes. The centre through route, the
/// crosswalks and the gallery entrance remain clear, including at the hub.
pub fn bays(c: &PitRoomContext) -> Vec<Vehicle> {
    let Some((i, j)) = city::block(c.seed, (c.x, c.y)) else {
        return vec![];
    };
    let base = ((j + 2) * 5 + i + 2) as u8 * PER_BLOCK;
    let market = i == 0 && j == 0;
    let mut slots = Vec::with_capacity(7);
    let mut park = |n, x: f32, y: f32, a: f32| {
        slots.push(Vehicle {
            drive: Drive::new(base + n, a, 0.),
            x,
            y,
        });
    };
    if market {
        park(1, 2.06, 8.73, FRAC_PI_2);
        park(2, -10.60, 2.03, PI);
        park(3, -2.41, -8.1, -FRAC_PI_2);
        park(4, 7.52, -2.57, 0.);
        park(5, 13.76, -2.51, 0.);
        park(6, 2.87, -6.90, PI);
        park(7, -2.89, 6.87, 0.);
        return slots;
    }
    let h = grid::mix(c.seed, 804, c.x, c.y);
    // The direct roads out from the market have a full clear lane.
    if j != 0 && h & 3 != 0 {
        park(1, 9.7, -2.06, 0.);
    }
    if i != 0 && h & 4 != 0 {
        park(2, 2.03, 11., FRAC_PI_2);
    }
    if h & 8 != 0 {
        park(3, -2.40, -8.8, -FRAC_PI_2);
    }
    if h & 16 != 0 {
        park(4, -6.94, 2.53, PI);
    }
    if h & 32 != 0 {
        park(5, 14.72, -2.55, 0.);
    }
    if h & 64 != 0 {
        park(6, 2.89, -7.17, -FRAC_PI_2);
    }
    if h & 128 != 0 {
        park(7, -2.91, 7.06, FRAC_PI_2);
    }
    if h & 256 != 0 {
        park(8, -2.06, -14.38, -FRAC_PI_2);
    }
    if j != 0 && h & 512 != 0 {
        park(9, -13.67, 2.03, PI);
    }
    if i != 0 && h & 1024 != 0 && h & 4 == 0 {
        park(10, 2.06, 13.8, FRAC_PI_2);
    }
    slots
}

/// An empty byte string denotes the generated inventory. A header alone
/// means somebody really took the last vehicle. Each row is 7 bytes.
#[derive(Clone, Debug, Default)]
pub struct Parking(pub Vec<Vehicle>);

impl Parking {
    pub fn read(c: &PitRoomContext, bytes: &[u8]) -> Self {
        let default = || Self(bays(c));
        if bytes.first() != Some(&FORMAT)
            || !(bytes.len() - 1).is_multiple_of(ROW)
            || bytes.len() > 1 + ROW * LAST as usize
            || city::block(c.seed, (c.x, c.y)).is_none()
        {
            return default();
        }
        let mut out = Self::default();
        for row in bytes[1..].as_chunks::<ROW>().0 {
            let coord = |i| f32::from(i16::from_le_bytes([row[i], row[i + 1]])) * 0.001;
            let drive = Drive(
                u32::from(row[0]) | (u32::from(u16::from_le_bytes([row[5], row[6]])) & 16383) << 8,
            );
            let (x, y) = (coord(1), coord(3));
            if drive.kind().is_none()
                || x.abs().max(y.abs()) > HALF + super::PASSAGE
                || out.0.iter().any(|v| v.drive.id() == drive.id())
            {
                return default();
            }
            out.0.push(Vehicle { drive, x, y });
        }
        out
    }

    pub fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + self.0.len() * ROW);
        out.push(FORMAT);
        for v in &self.0 {
            out.push(v.drive.id());
            for coord in [v.x, v.y] {
                out.extend_from_slice(&((coord * 1000.).round() as i16).to_le_bytes());
            }
            out.extend_from_slice(&(((v.drive.0 >> 8) & 16383) as u16).to_le_bytes());
        }
        out
    }

    pub fn put(&mut self, state: PitState) {
        if let Some(mut v) = Vehicle::of(state) {
            self.take(v.drive);
            v.drive = Drive::new(v.drive.id(), v.drive.yaw(), 0.);
            v.x = (v.x * 1000.).round() * 0.001;
            v.y = (v.y * 1000.).round() * 0.001;
            self.0.push(v);
        }
    }

    fn take(&mut self, drive: Drive) {
        self.0.retain(|v| v.drive.id() != drive.id());
    }

    pub fn nearby(&self, state: PitState) -> Option<Vehicle> {
        if !state.grounded()
            || state.travel & (living::MODE | living::FLYING) != living::FOOT
            || state.z.abs() > 0.37
        {
            return None;
        }
        self.0
            .iter()
            .map(|&v| (v.nearest(state.x, state.y), v))
            .filter(|(d, _)| *d <= 1.08)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, v)| v)
    }

    pub(super) fn install(&self, ground: &mut Colliders) {
        for &v in &self.0 {
            let s = v.drive.kind().unwrap().chassis();
            for p in v.probes(s) {
                ground
                    .push(Collider::cylinder(p, s.width, s.height).on_layers(super::LAYER_PARKED));
            }
        }
    }
}

fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

enum Contact {
    Solid,
    Kerb([f32; 2]),
}

impl Contact {
    /// Resolve a shallow impact into motion along the kerb. Remove only
    /// the inward component, spending some of the remaining speed on tyre
    /// scrub. A broadside skid or a direct hit must still stop the vehicle.
    fn glance(self, from: Vehicle, next: PitState, s: Chassis) -> Option<PitState> {
        let Self::Kerb([nx, ny]) = self else {
            return None;
        };
        let normal = nx * next.vx + ny * next.vy;
        let along = nx * next.vy - ny * next.vx;
        let [u, w] = from.drive.axis();
        let across = nx * u + ny * w;
        // Require both the motion and the body to be within about 25°
        // of the tangent, including when reversing.
        if along.abs() < 0.01 || -normal > 0.46 * along.abs() || across.abs() > 0.42 {
            return None;
        }
        let roll = along - (0.38 * (-normal).max(0.)).copysign(along);
        let vx = nx * normal.max(0.) - ny * roll;
        let vy = ny * normal.max(0.) + nx * roll;
        // Contact at the leading wheel straightens the chassis over the
        // wheelbase. Limit yaw as for a free turn and retain pedal flags.
        let align = across * (u * ny - w * nx) * (roll.abs() * DT / s.axles).min(1.);
        let yaw = from.drive.yaw() - align.clamp(-MAX_YAW_RATE * DT, MAX_YAW_RATE * DT);
        Some(canonicalize(PitState {
            x: from.x + vx * DT,
            y: from.y + vy * DT,
            vx,
            vy,
            drive: Drive(next.drive).with_yaw(yaw).0,
            ..next
        }))
    }
}

impl RoomMovement {
    pub fn parking(&self) -> &Parking {
        &self.parking
    }

    pub fn parking_bytes(&self) -> Vec<u8> {
        if self.city.is_empty() {
            Vec::new()
        } else {
            self.parking.pack()
        }
    }

    pub fn restore_parking(&mut self, bytes: &[u8]) {
        self.parking = Parking::read(&self.context, bytes);
        self.ground.truncate(self.curb);
        self.parking.install(&mut self.ground);
    }

    /// Change ownership before the next player's input, even when both
    /// interact on the very same tick. Never run during a predictor replay.
    pub fn transfer_vehicle(&mut self, before: PitState, after: PitState) -> bool {
        let from = Drive(before.drive);
        let to = Drive(after.drive);
        if from.id() == to.id() {
            return false;
        }
        if from.kind().is_some() {
            self.parking.put(before);
        }
        if to.kind().is_some() {
            self.parking.take(to);
        }
        self.ground.truncate(self.curb);
        self.parking.install(&mut self.ground);
        true
    }

    /// Walk clear of the parked footprint, trying both doors before the
    /// ends. A narrow gap must never deposit the rider in a wall or a car.
    pub fn leave_vehicle(&self, state: PitState) -> Option<PitState> {
        let v = Vehicle::of(state)?;
        let s = v.drive.kind()?.chassis();
        let side = s.width + 0.58;
        let end = s.half + 0.62;
        for (along, left) in [
            (0., side),
            (0., -side),
            (-end, 0.),
            (end, 0.),
            (-s.half * 0.6, side),
            (-s.half * 0.6, -side),
        ] {
            let [x, y] = v.point(along, left);
            if x.abs().max(y.abs()) < HALF - 0.42
                && !self.ground.overlaps([x, y], 0.38, [0.1, 1.78], LAYER_PIECE)
                && self
                    .parking
                    .0
                    .iter()
                    .all(|other| other.drive.id() == v.drive.id() || other.nearest(x, y) > 0.42)
            {
                return Some(canonicalize(PitState {
                    x,
                    y,
                    ambient: state.ambient,
                    travel: (state.travel & living::LIFT) | living::USING,
                    ..Default::default()
                }));
            }
        }
        None
    }

    pub(super) fn road_step(&self, state: PitState, input: PitInput) -> Option<PitState> {
        let use_key = input.buttons & PitInput::INTERACT != 0;
        let toggle = use_key && state.travel & living::USING == 0;
        let travel =
            WHEELS | (state.travel & living::LIFT) | if use_key { living::USING } else { 0 };
        let Some(v) = Vehicle::of(state) else {
            if !toggle {
                return None;
            }
            let v = self.parking.nearby(state)?;
            return Some(canonicalize(PitState {
                x: v.x,
                y: v.y,
                travel,
                drive: v.drive.0,
                ambient: state.ambient,
                ..Default::default()
            }));
        };
        let kind = v.drive.kind()?;
        let s = kind.chassis();
        if toggle && length(state.vx, state.vy) <= STOP && v.can_park() {
            if let Some(next) = self.leave_vehicle(state) {
                return Some(next);
            }
        }

        let throttle = (input.my as f32 / 127.).clamp(-1., 1.);
        let brake = input.attack() || input.jump() || use_key;
        let hand = (input.buttons & PitInput::DASH != 0 || input.guard()) && kind.enclosed();
        let [fx, fy] = v.drive.axis();
        // Steering changes the direction of travel. Keep the measured
        // road speed through a rolling turn, including the lateral motion
        // of the body centre about the rear contact patch.
        let speed = length(state.vx, state.vy).copysign(state.vx * fx + state.vy * fy);
        let opposed = speed.abs() > 0.05 && speed * throttle < 0.;
        let pressure = throttle.abs();
        let slowing = brake || hand || opposed;
        let target = if slowing {
            0.
        } else if throttle < 0. {
            throttle * s.reverse
        } else {
            throttle * s.speed
        };
        let coasting = target.abs() < 0.01 || speed.abs() > target.abs();
        let rate = if hand {
            0.69 * s.brakes
        } else if brake {
            s.brakes
        } else if opposed {
            s.brakes * pressure
        } else if coasting {
            s.drag + speed * speed * 0.0036
        } else if throttle < 0. {
            pressure * s.pull.min(2.7)
        } else {
            pressure * s.pull * (1. - 0.62 * (speed / s.speed).powi(2)).max(0.1)
        };
        let initial_speed = speed.abs();
        let speed = approach(speed, target, rate * DT);
        // A/D (positive stick right) turn the front wheel, never the camera.
        // The wheel eases to lock and self-centres. Speed progressively
        // limits curvature; a locked rear axle breaks lateral traction.
        let wheel = approach(
            v.drive.steer(),
            -(input.mx as f32 / 127.).clamp(-1., 1.),
            s.response * DT,
        );
        let angle = wheel * s.lock;
        // A bicycle model. The rear contact rolls along the chassis,
        // the front along the steered wheel. At the midpoint the tangent
        // is different from either. Rotating about the centre would drive
        // the rear corner through the kerb before a parked car could leave.
        let rear = match kind {
            Kind::Skateboard | Kind::Skates => 0., // symmetric carving
            _ => 0.5 * s.axles,
        };
        let curvature = libm::tanf(angle) / s.axles;
        let path = curvature / (1. + (curvature * rear).powi(2)).sqrt();
        // Braking and turning share the tyre contact patch. Locking the
        // rear axle with the handbrake allows more yaw but less side force.
        let available = s.grip * if slowing { 0.74 } else { 1. };
        let limit = if hand { s.grip * 1.37 } else { available };
        let max_turn = (limit / speed.abs().max(0.5)).min(MAX_YAW_RATE);
        let yaw_rate = (speed * path).clamp(-max_turn, max_turn);
        let mut drive = Drive::new(v.drive.id(), v.drive.yaw() + yaw_rate * DT, wheel);
        let [fx, fy] = drive.axis();
        let sin = if speed.abs() > 0.01 {
            rear * yaw_rate / speed
        } else {
            0.
        };
        let cos = (1. - sin * sin).max(0.).sqrt();
        let (u, w) = (fx * cos - fy * sin, fy * cos + fx * sin);
        // Deceleration scales the entire velocity vector before tyre
        // grip bends it. Keeping full lateral speed under braking could
        // push the vehicle outwards even on an initially straight path.
        let retained = (speed.abs() / initial_speed.max(0.001)).min(1.);
        let lateral = (state.vy * u - state.vx * w) * retained;
        let grip = if hand { s.grip * 0.19 } else { available };
        let slip = approach(lateral, 0., grip * DT).clamp(-speed.abs(), speed.abs());
        let motion = (speed * speed - slip * slip).max(0.).sqrt().copysign(speed);
        let vx = motion * u - slip * w;
        let vy = motion * w + slip * u;
        drive.0 |= (u32::from(slowing) << 29)
            | (u32::from(!slowing && throttle.abs() > 0.05) << 30)
            | (u32::from(hand && slip.abs() > 0.18) << 31);
        let next = canonicalize(PitState {
            x: state.x + vx * DT,
            y: state.y + vy * DT,
            vx,
            vy,
            drive: drive.0,
            travel,
            ambient: state.ambient,
            ..Default::default()
        });
        // Sweep both the intended path and any deflected path. A scrape
        // along the kerb still has to clear parked cars, posts and gates.
        let sweep = |end: PitState| {
            let target = Drive(end.drive);
            let angle = (target.yaw() - v.drive.yaw() + PI).rem_euclid(TAU) - PI;
            let dx = end.x - v.x;
            let dy = end.y - v.y;
            let distance = length(dx, dy) + angle.abs() * s.half;
            let n = (distance / 0.16).ceil().max(1.) as u32;
            (1..=n).find_map(|i| {
                let t = i as f32 / n as f32;
                let at = Vehicle {
                    drive: if i == n {
                        target
                    } else {
                        Drive::new(target.id(), v.drive.yaw() + angle * t, wheel)
                    },
                    x: v.x + dx * t,
                    y: v.y + dy * t,
                };
                self.road_contact(v, at, kind, s)
            })
        };
        if let Some(contact) = sweep(next) {
            if let Some(slide) = contact.glance(v, next, s).filter(|&p| sweep(p).is_none()) {
                return Some(slide);
            }
            // Keep steering authority while stopped so the driver can back
            // out of a tight corner without rotating through the obstacle.
            let stop = Drive::new(drive.id(), v.drive.yaw(), wheel).0 | (1 << 29);
            return Some(canonicalize(PitState {
                vx: 0.,
                vy: 0.,
                drive: stop,
                travel,
                ..state
            }));
        }
        Some(next)
    }

    fn road_contact(&self, from: Vehicle, v: Vehicle, kind: Kind, s: Chassis) -> Option<Contact> {
        if self
            .parking
            .0
            .iter()
            .any(|&p| p.drive.id() != v.drive.id() && v.blocked_by(Some(from), p))
        {
            return Some(Contact::Solid);
        }
        let limit = if kind.enclosed() { KERB + 0.04 } else { 4.5 };
        // Leave enough room for the driver to get out at the city gate.
        let edge = HALF - s.width - 0.22;
        let closed = |coord: f32, plus, minus| {
            coord.abs() > edge && self.open & if coord > 0. { plus } else { minus } == 0
        };
        for p @ [x, y] in v.probes(s) {
            if closed(x, 1, 2)
                || closed(y, 4, 8)
                || self
                    .ground
                    .overlaps(p, s.width, [0.09, s.height.max(1.8)], LAYER_PIECE)
            {
                return Some(Contact::Solid);
            }
            // The gradient of the rounded pavement corner shared with the
            // road shader. On a straight it reduces to one axis.
            let dx = (limit + 1. - x.abs()).max(0.);
            let dy = (limit + 1. - y.abs()).max(0.);
            let distance = length(dx, dy);
            if distance < 1. + s.width {
                if distance < 0.0001 {
                    return Some(Contact::Solid);
                }
                return Some(Contact::Kerb([
                    -x.signum() * dx / distance,
                    -y.signum() * dy / distance,
                ]));
            }
        }
        None
    }
}

fn approach(from: f32, to: f32, step: f32) -> f32 {
    from + (to - from).clamp(-step, step)
}

#[cfg(test)]
mod tests;
