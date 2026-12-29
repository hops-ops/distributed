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

mod boarding;
pub use boarding::Boarding;
pub mod crowd;
mod damage;
mod drive;
pub mod incident;
mod motion;
pub mod ruts;
mod seats;
pub mod taxi;
pub use drive::{Impact, Obstacle};
pub use seats::Seat;

pub const WHEELS: u8 = 5;
pub const KERB: f32 = 3.06;
pub use damage::Panels;
pub const STOP: f32 = 0.65;
const LAST: u8 = 250;
const PER_BLOCK: u8 = 10;
const RAISED: u8 = 2;
const OCCUPIED: u8 = 4;
const SERVICE: u8 = 5;
const DAMAGED: u8 = 3;
const FORMAT: u8 = 1;

/// The livery and number originate in a district. Several car bodies can share the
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
                    5.74, 1.92, 2.77, 3.44, 0.63, 11.8, 3.4, 2.95, 5.5, 6.1, 0.32, 2.8,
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
    /// Only a resident at the wheel can hold a local route.
    pub taxi: Option<taxi::Taxi>,
    /// Seats occupied by local residents. The authority moves this mask
    /// from the parking row to the driver and back, independently of input.
    pub locals: u8,
    pub drive: Drive,
    pub dents: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vehicle {
    /// The unique physical vehicle. A passenger is never another collider,
    /// another source of parking rows, or a second collision impulse.
    pub fn of(state: PitState) -> Option<Self> {
        if Seat::of(state.travel).passenger() {
            return None;
        }
        Self::under(state)
    }

    pub fn under(state: PitState) -> Option<Self> {
        let drive = Drive(state.drive);
        drive.kind().map(|_| Self {
            drive,
            locals: 0,
            taxi: None,
            dents: state.dents,
            x: state.x,
            y: state.y,
            z: state.z,
        })
    }

    pub fn point(self, forward: f32, left: f32) -> [f32; 2] {
        let [u, v] = self.drive.axis();
        [
            self.x + forward * u - left * v,
            self.y + forward * v + left * u,
        ]
    }

    pub fn nearest(self, x: f32, y: f32) -> f32 {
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

    // Plates are unique at home but can repeat after a long journey.
    // Boarding transfers only the vehicle at this point, even in a room
    // containing another car from the same slot of a different district.
    pub fn same_spot(self, other: Self) -> bool {
        self.drive.id() == other.drive.id()
            && (self.x - other.x).abs() < 0.002
            && (self.y - other.y).abs() < 0.002
            && (self.z - other.z).abs() < 0.004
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
        if self.z >= other.z + other.drive.kind().unwrap().chassis().height
            || other.z >= self.z + shape.height
            || (self.x - other.x).abs().max((self.y - other.y).abs()) > shape.half + 3.
        {
            return false;
        }
        self.probes(shape)
            .any(|[x, y]| other.nearest(x, y) < shape.width)
    }
}

/// Street fittings with solid bases in plan coordinates. The four corners
/// are outside the traffic envelope. A clear strip remains for pedestrians.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitting {
    Light,
    Stop,
    Hydrant,
    Bin,
    Utility,
}

pub const FITTINGS: [(Fitting, f32, f32, f32, f32); 8] = [
    (Fitting::Light, 3.54, 3.54, 0.137, 3.9),
    (Fitting::Light, -3.54, -3.54, 0.137, 3.9),
    (Fitting::Stop, -3.57, 3.54, 0.081, 2.43),
    (Fitting::Stop, 3.57, -3.54, 0.081, 2.43),
    (Fitting::Hydrant, -3.57, -6.25, 0.171, 0.76),
    (Fitting::Bin, 3.54, 17.43, 0.225, 0.87),
    (Fitting::Utility, 3.72, -12.8, 0.16, 6.6),
    (Fitting::Utility, -3.72, 12.8, 0.16, 6.6),
];

pub(super) fn fixtures(ground: &mut Colliders, damage: &city::Damage) {
    for (i, (_, x, y, r, h)) in FITTINGS.into_iter().enumerate() {
        if damage.fallen(i).is_some() {
            continue;
        }
        ground.push(Collider::cylinder([x, y], r, h).on_layers(super::LAYER_FIXTURE));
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
    let mut slots = Vec::with_capacity(8);
    let mut park = |n, x: f32, y: f32, a: f32| {
        let drive = Drive::new(base + n, a, 0.);
        slots.push(Vehicle {
            taxi: None,
            locals: crowd::waiting(c.seed, drive),
            drive,
            dents: 0,
            x,
            y,
            z: 0.,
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
        // A second sedan by the east kerb. Leave the northbound one
        // empty so the first ride is immediately available.
        park(8, 15.73, 2.06, PI);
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

/// An empty byte string selects the generated bays. A header alone is
/// an emptied block. Flat spots retain the original seven-byte rows.
/// Slopes and elevated floors add signed height in two-millimetre units.
#[derive(Clone, Debug, Default)]
pub struct Parking(pub Vec<Vehicle>);

impl Parking {
    pub fn read(c: &PitRoomContext, bytes: &[u8]) -> Self {
        let default = || Self(bays(c));
        let size = match bytes.first() {
            Some(&FORMAT) => 7,
            Some(&RAISED) => 9,
            Some(&DAMAGED) => 13,
            Some(&OCCUPIED) => 14,
            Some(&SERVICE) => 19,
            _ => return default(),
        };
        if !(bytes.len() - 1).is_multiple_of(size) || bytes.len() > 1 + size * LAST as usize {
            return default();
        }
        let mut out = Self::default();
        for row in bytes[1..].chunks_exact(size) {
            let coord = |i| f32::from(i16::from_le_bytes([row[i], row[i + 1]])) * 0.001;
            let drive = Drive(
                u32::from(row[0]) | (u32::from(u16::from_le_bytes([row[5], row[6]])) & 16383) << 8,
            );
            let v = Vehicle {
                taxi: None,
                drive,
                x: coord(1),
                y: coord(3),
                z: if size >= 9 { coord(7) * 2. } else { 0. },
                locals: row.get(13).copied().unwrap_or(0),
                dents: if size >= 13 {
                    u32::from_le_bytes([row[9], row[10], row[11], row[12]])
                } else {
                    0
                },
            };
            if drive
                .kind()
                .is_none_or(|k| v.locals != 0 && (!k.enclosed() || v.locals & !k.seats() != 0))
                || v.x.abs().max(v.y.abs()) > HALF + super::PASSAGE
                || v.z.abs() > 64.
                || out.0.iter().any(|other| v.same_spot(*other))
            {
                return default();
            }
            if size == 19 && row[14] != 0 {
                let Some(taxi) = taxi::Taxi::read(&row[14..]).and_then(|t| t.restore(v)) else {
                    return default();
                };
                out.0.push(taxi);
            } else {
                out.0.push(v);
            }
        }
        out
    }

    pub fn pack(&self) -> Vec<u8> {
        self.encode(true)
    }

    fn encode(&self, save: bool) -> Vec<u8> {
        let occupied = self.0.iter().any(|v| v.locals != 0 || v.taxi.is_some());
        let damaged = occupied || self.0.iter().any(|v| v.dents != 0);
        let raised = damaged || self.0.iter().any(|v| v.z.abs() >= 0.001);
        let service = self.0.iter().any(|v| v.taxi.is_some());
        let (format, size) = if service {
            (SERVICE, 19)
        } else if occupied {
            (OCCUPIED, 14)
        } else if damaged {
            (DAMAGED, 13)
        } else if raised {
            (RAISED, 9)
        } else {
            (FORMAT, 7)
        };
        let mut out = Vec::with_capacity(1 + self.0.len() * size);
        out.push(format);
        for v in &self.0 {
            out.push(v.drive.id());
            for coord in [v.x, v.y] {
                out.extend_from_slice(&((coord * 1000.).round() as i16).to_le_bytes());
            }
            out.extend_from_slice(&(((v.drive.0 >> 8) & 16383) as u16).to_le_bytes());
            if raised {
                out.extend_from_slice(&((v.z * 500.).round() as i16).to_le_bytes());
            }
            if damaged {
                out.extend_from_slice(&v.dents.to_le_bytes());
            }
            if occupied {
                out.push(v.locals);
            }
            if service {
                let mut info = v.taxi.map_or([0; 5], taxi::Taxi::bytes);
                if !save {
                    // No curb patch for each tenth of a second at a stop.
                    info[4] = 0;
                }
                out.extend_from_slice(&info);
            }
        }
        out
    }

    pub fn put(&mut self, state: PitState, locals: u8) {
        if let Some(mut v) = Vehicle::of(state) {
            v.locals = locals;
            self.take(v);
            v.drive = Drive::new(v.drive.id(), v.drive.yaw(), 0.);
            v.x = (v.x * 1000.).round() * 0.001;
            v.y = (v.y * 1000.).round() * 0.001;
            v.z = (v.z * 500.).round() * 0.002;
            self.0.push(v);
        }
    }

    fn take(&mut self, at: Vehicle) -> u8 {
        let Some(i) = self.0.iter().position(|v| v.same_spot(at)) else {
            return 0;
        };
        self.0.remove(i).locals
    }

    pub fn nearby(&self, state: PitState) -> Option<Vehicle> {
        self.0
            .iter()
            .copied()
            .filter(|v| v.reachable(state))
            .min_by(|a, b| {
                a.nearest(state.x, state.y)
                    .total_cmp(&b.nearest(state.x, state.y))
            })
    }

    pub(super) fn install(&self, ground: &mut Colliders) {
        for &v in &self.0 {
            let s = v.drive.kind().unwrap().chassis();
            for p in v.probes(s) {
                ground.push_with_base(
                    Collider::cylinder(p, s.width, v.z + s.height).on_layers(super::LAYER_PARKED),
                    v.z,
                );
            }
        }
    }
}

fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

impl RoomMovement {
    pub fn parking(&self) -> &Parking {
        &self.parking
    }

    pub fn parking_bytes(&self) -> Vec<u8> {
        self.encode_parking(true)
    }

    pub fn visible_parking(&self) -> Vec<u8> {
        self.encode_parking(false)
    }

    fn encode_parking(&self, save: bool) -> Vec<u8> {
        if self.layout.city.is_empty() && self.parking.0.is_empty() {
            Vec::new()
        } else {
            self.parking.encode(save)
        }
    }

    pub fn restore_parking(&mut self, bytes: &[u8]) {
        self.parking = Parking::read(&self.context, bytes);
        self.ground.truncate(self.curb);
        self.parking.install(&mut self.ground);
    }

    /// Only change seats. Neither the footprint nor the colliders move.
    pub fn unseat(&mut self, vehicle: Vehicle, seat: Seat) -> bool {
        let Some(v) = self.parking.0.iter_mut().find(|v| v.same_spot(vehicle)) else {
            return false;
        };
        let present = v.locals & seat.mask() != 0;
        v.locals &= !seat.mask();
        if seat == Seat::DRIVER {
            v.end_service();
        }
        present
    }

    /// Change ownership before the next player's input, even when both
    /// interact on the very same tick. Never run during a predictor replay.
    pub fn transfer_vehicle(&mut self, before: PitState, after: PitState, locals: &mut u8) -> bool {
        if Seat::of(before.travel).passenger() || Seat::of(after.travel).passenger() {
            return false;
        }
        let from = Drive(before.drive);
        let to = Drive(after.drive);
        if from.id() == to.id() {
            return false;
        }
        if from.kind().is_some() {
            self.parking.put(before, std::mem::take(locals));
        }
        if let Some(v) = Vehicle::of(after) {
            *locals = self.parking.take(v);
        }
        self.ground.truncate(self.curb);
        self.parking.install(&mut self.ground);
        true
    }
}

#[cfg(test)]
mod tests;
