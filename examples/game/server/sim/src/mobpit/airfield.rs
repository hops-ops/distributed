//! The Kestrel Sound airfield is one Mob Pit authority. At cruise speed
//! a normal doorway would need to move ownership twice a second. Here the
//! apron, the western passage, the mountains and their airspace share one clock.
mod attitude;
use attitude::Axes;
mod contact;
mod cruise;
pub use cruise::cruise;
mod dynamics;
mod wind;
pub use wind::Wind;
pub mod islands;
pub use dynamics::returning;

use super::{PitInput, PitState, RATES};
use crate::arena::{self, DT};
use distributed_game::FieldType;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub const ROOM: (i32, i32) = (428, -106);
// The 22 m grid step cannot be represented at a 1.4 km quantizer endpoint.
// Preserve the exact already-snapped player coordinates. Vertical and
// velocity quantizers gain high bits without changing their step.
pub const POSITION: FieldType = FieldType::F32;
pub const ELEVATION: FieldType = FieldType::quant_centered(1024., 22);
pub const VELOCITY: FieldType = FieldType::quant_centered(128., 15);
pub const LIMIT: f32 = 3170.;
/// A straight air corridor with a turning area at each end. Keep the
/// original north, south and east boundaries and extend only to the west.
pub const PASSAGE: f32 = islands::EXTENSION;
pub fn in_chart(x: f32, y: f32) -> bool {
    x > -PASSAGE - LIMIT && x < LIMIT && y.abs() < LIMIT
}
// Even at maximum speed, leave room for the automatic turn at the chart edge.
pub const TURN_BACK: f32 = LIMIT - 340.;
pub const CEILING: f32 = 560.;
pub const HOLD: u8 = 12;
pub const BOARD: u8 = 78;
pub const RESCUE: u8 = 100;
pub const FULL: u8 = 240;
/// Longitudinal station of the tricycle gear. Leave the rear doorpost and
/// step unobstructed for the pilot passing between the wheel and door.
pub const MAIN_AXLE: f32 = -1.12;
/// Mast station, height above the skids and blade tip radius.
pub const HUB: [f32; 3] = [-0.18, 3.16, 5.19];
pub const LIFTOFF: f32 = 17.;
pub const STALL: f32 = 13.5;
pub const COUNT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Helicopter,
    Plane,
}

/// A slot is a physical tail number, stable across changes of pilot.
pub fn kind(slot: u8) -> Kind {
    if slot % 2 == 1 {
        Kind::Helicopter
    } else {
        Kind::Plane
    }
}

impl Kind {
    /// Forward and starboard distance of the step on the pilot's side.
    pub fn door(self) -> [f32; 2] {
        match self {
            Self::Helicopter => [0.75, 1.65],
            Self::Plane => [0.36, 1.46],
        }
    }

    /// Horizontal collision primitives in aircraft coordinates. The plane's
    /// wing clears a person on foot. Its wheels and propeller do not.
    fn hull(self) -> &'static [[f32; 3]] {
        match self {
            Self::Helicopter => &[
                [1.25, 0., 0.86],
                [0., 0., 0.93],
                [-1.3, 0., 0.74],
                [-2.3, 0., 0.44],
                [-3.2, 0., 0.33],
                [-4.1, 0., 0.27],
                [-5., 0., 0.23],
                [-5.8, 0., 0.31],
            ],
            Self::Plane => &[
                [2.4, 0., 0.58],
                [1.45, 0., 0.62],
                [0.32, 0., 0.72],
                [-0.75, 0., 0.62],
                [-1.74, 0., 0.49],
                [-2.62, 0., 0.35],
                [-3.4, 0., 0.26],
                [-4.1, 0., 0.25],
                [-4.1, 0.94, 0.28],
                [-4.1, -0.94, 0.28],
                [-4.1, 1.67, 0.25],
                [-4.1, -1.67, 0.25],
                [MAIN_AXLE, 1.14, 0.24],
                [MAIN_AXLE, -1.14, 0.24],
            ],
        }
    }
}

/// The same compact report represents a parked aircraft or a moving obstacle.
/// An occupied aircraft travels with the player entity. Only an empty stand
/// can be claimed, and only by the player standing at its step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    pub slot: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub occupied: bool,
}

pub const HOME: [Stand; COUNT] = [
    Stand {
        slot: 1,
        x: -8.55,
        y: 0.20,
        z: 0.,
        heading: -0.55,
        occupied: false,
    },
    Stand {
        slot: 2,
        x: 8.35,
        y: 0.,
        z: 0.,
        heading: 0.,
        occupied: false,
    },
    Stand {
        slot: 3,
        x: -25.0,
        y: 1.,
        z: 0.,
        heading: -0.20,
        occupied: false,
    },
    Stand {
        slot: 4,
        x: -21.0,
        y: -14.,
        z: 0.,
        heading: 0.,
        occupied: false,
    },
];

impl Stand {
    pub fn local(self, forward: f32, right: f32) -> [f32; 2] {
        let (sin, cos) = direction(self.heading);
        [
            self.x + forward * cos + right * sin,
            self.y + forward * sin - right * cos,
        ]
    }
    pub fn step(self) -> [f32; 2] {
        let [x, y] = kind(self.slot).door();
        self.local(x, y)
    }
    pub fn blocks(self, x: f32, y: f32, z: f32) -> bool {
        if (x - self.x).abs() > 8.
            || (y - self.y).abs() > 8.
            || z + 1.6 < self.z
            || z > self.z + 2.5
        {
            return false;
        }
        let (sin, cos) = direction(self.heading);
        let (dx, dy) = (x - self.x, y - self.y);
        let (f, r) = (cos * dx + sin * dy, sin * dx - cos * dy);
        kind(self.slot).hull().iter().any(|&[a, b, radius]| {
            (f - a) * (f - a) + (r - b) * (r - b) < (radius + 0.38) * (radius + 0.38)
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Walk,
    Boarding,
    Cold,
    Running,
    Stopping,
    Exiting,
    Wreck,
}

/// Once seated, the word that held the approach offset carries the mechanical
/// state instead. This is part of each prediction checkpoint, including during
/// an engine-out glide. No local timer or frame rate enters the simulation.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Systems {
    /// Engine speed, independent of the freewheeling rotor or propeller.
    pub drive: u8,
    pub damage: u8,
    /// Decaying contact impulse for gear, cockpit, smoke and impact sound.
    pub impact: u8,
    /// Flow separation on the wing, in 127ths.
    pub stall: u8,
    pub cut: bool,
}

impl Systems {
    fn packed(self) -> u32 {
        u32::from_le_bytes([
            self.drive,
            self.damage,
            self.impact,
            self.stall.min(127) | (u8::from(self.cut) << 7),
        ])
    }

    fn read(word: u32) -> Self {
        let [drive, damage, impact, flow] = word.to_le_bytes();
        Self {
            drive,
            damage,
            impact,
            stall: flow & 127,
            cut: flow & 128 != 0,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pilot {
    pub slot: u8,
    pub phase: Phase,
    pub ticks: u8,
    pub rpm: u8,
    pub power: u8,
    pub yaw: f32,
    pub pitch: f32,
    /// Positive is starboard wing down.
    pub bank: f32,
    pub turn: f32,
    /// Actual lateral and longitudinal stick deflections in sevenths of full travel.
    /// Present during free rotation. Landing restores the door timer.
    pub surfaces: Option<[i8; 2]>,
    /// Actual foot position at the start of the boarding animation.
    pub approach: [f32; 2],
    pub systems: Systems,
}

fn signed(v: f32, scale: f32) -> u32 {
    u32::from((v * scale).round().clamp(-32767., 32767.) as i16 as u16)
}
fn pair(x: f32, y: f32, scale: f32) -> u32 {
    signed(x, scale) | (signed(y, scale) << 16)
}
fn unpack(v: u32, scale: f32) -> [f32; 2] {
    [v, v >> 16].map(|n| f32::from(n as i16) / scale)
}

impl Pilot {
    // A running pilot cannot operate the door in flight. Slots 0..=12
    // count the held interaction on the ground. The other 225 combinations
    // carry both control surfaces, including their return through neutral.
    fn controls_byte(self) -> u8 {
        if self.phase == Phase::Running {
            if let Some([roll, pull]) = self.surfaces {
                let encode = |v: i8| (v.clamp(-7, 7) + 7) as u8;
                return 16 + encode(roll) * 15 + encode(pull);
            }
        }
        self.ticks
    }

    /// Four delta-coded words in the player view. No flight fields enter
    /// doorway tickets, and a walker ordinarily sends four unchanged zeros.
    pub fn words(self) -> [u32; 4] {
        [
            u32::from_le_bytes([
                self.slot | (self.phase as u8) << 4,
                self.controls_byte(),
                self.rpm,
                self.power,
            ]),
            // Pitch stays within a quadrant. Bank, like heading, must
            // cover the entire circle without saturating the signed half.
            signed(self.pitch, 16384.) | (signed(self.bank, 10000.) << 16),
            pair(self.yaw, self.turn, 10000.),
            match self.phase {
                Phase::Boarding | Phase::Exiting => pair(self.approach[0], self.approach[1], 4096.),
                _ => self.systems.packed(),
            },
        ]
    }
    pub fn read([motor, tilt, course, entry]: [u32; 4]) -> Self {
        let [code, ticks, rpm, power] = motor.to_le_bytes();
        let phase = match code >> 4 {
            1 => Phase::Boarding,
            2 => Phase::Cold,
            3 => Phase::Running,
            4 => Phase::Stopping,
            5 => Phase::Exiting,
            6 => Phase::Wreck,
            _ => Phase::Walk,
        };
        let slot = code & 15;
        if usize::from(slot) > COUNT || (slot == 0) != (phase == Phase::Walk) {
            return Self::default();
        }
        let pitch = f32::from(tilt as i16) / 16384.;
        let bank = f32::from((tilt >> 16) as i16) / 10000.;
        let surfaces = (phase == Phase::Running && (16..=240).contains(&ticks)).then(|| {
            let axes = ticks - 16;
            [(axes / 15) as i8 - 7, (axes % 15) as i8 - 7]
        });
        let [yaw, turn] = unpack(course, 10000.);
        let (approach, systems) = match phase {
            Phase::Boarding | Phase::Exiting => (unpack(entry, 4096.), Systems::default()),
            _ => ([0.; 2], Systems::read(entry)),
        };
        Self {
            slot,
            phase,
            ticks: if surfaces.is_some() { 0 } else { ticks },
            surfaces,
            rpm,
            power,
            pitch,
            bank,
            yaw,
            turn,
            approach,
            systems,
        }
    }
    pub fn vehicle(self, s: PitState) -> Option<Stand> {
        (self.slot > 0).then_some(Stand {
            slot: self.slot,
            x: s.x,
            y: s.y,
            z: s.z,
            heading: self.yaw,
            occupied: true,
        })
    }
    /// Test the actual step before letting the pilot cut power. The same
    /// check runs on spin-down and throughout the climb down in case
    /// a neighbour taxis up to the door.
    pub fn exit_point(self, seed: u32, s: PitState, stands: &[Stand]) -> Option<[f32; 2]> {
        if !s.grounded() || speed(s) >= 0.42 {
            return None;
        }
        let [x, y] = self.vehicle(s)?.step();
        let deck = islands::terrain(seed, x, y);
        (deck > islands::SEA + 0.08
            && (deck - s.z).abs() < 0.70
            && !islands::solid(seed, x, y, deck, 0.45)
            && !stands
                .iter()
                .any(|v| v.slot != self.slot && v.blocks(x, y, deck)))
        .then_some([x, y])
    }

    pub fn boarding(self) -> f32 {
        match self.phase {
            Phase::Walk => 0.,
            Phase::Boarding => f32::from(self.ticks) / f32::from(BOARD),
            Phase::Exiting => 1. - f32::from(self.ticks) / f32::from(BOARD),
            _ => 1.,
        }
    }
}

pub fn spawn(id: u32) -> PitState {
    snap(PitState {
        x: (id % 3) as f32 * 0.5 - 0.5,
        y: -10.,
        ..Default::default()
    })
}

/// Use a fixed polynomial on the reduced quadrant. In particular, a native
/// libc sine and a browser intrinsic must never round opposite ways at a
/// wire grid boundary. The same approximation drives door and hull queries.
pub fn direction(angle: f32) -> (f32, f32) {
    let a = if angle > FRAC_PI_2 {
        PI - angle
    } else if angle < -FRAC_PI_2 {
        -PI - angle
    } else {
        angle
    };
    let b = a * a;
    let s = a
        * (1.
            + b * (-0.16666667
                + b * (0.008333331 + b * (-0.000198409 + b * (2.7526e-6 - b * 2.388e-8)))));
    let c = 1. + b * (-0.5 + b * (0.04166664 + b * (-0.00138884 + b * (2.476e-5 - b * 2.605e-7))));
    (s, if angle.abs() > FRAC_PI_2 { -c } else { c })
}
fn wrap(a: f32) -> f32 {
    if a > PI {
        a - TAU
    } else if a < -PI {
        a + TAU
    } else {
        a
    }
}
fn snap(s: PitState) -> PitState {
    PitState {
        x: arena::snap(POSITION, s.x),
        y: arena::snap(POSITION, s.y),
        z: arena::snap(ELEVATION, s.z),
        vx: arena::snap(VELOCITY, s.vx),
        vy: arena::snap(VELOCITY, s.vy),
        vz: arena::snap(VELOCITY, s.vz),
        ..s
    }
}
pub fn speed(s: PitState) -> f32 {
    (s.vx * s.vx + s.vy * s.vy).sqrt()
}

pub fn nearby(s: PitState, stands: &[Stand]) -> Option<Stand> {
    if !s.grounded() || s.dash > 0 || speed(s) > 1.5 {
        return None;
    }
    stands.iter().copied().find(|v| {
        let [x, y] = v.step();
        (s.x - x) * (s.x - x) + (s.y - y) * (s.y - y) < 1. && (s.z - v.z).abs() < 0.72
    })
}

fn walk(seed: u32, s: PitState, input: PitInput, stands: &[Stand]) -> PitState {
    let mut next = s.with_planar(arena::advance_with(
        s.planar(),
        input.movement(),
        &[],
        RATES,
    ));
    let free = |x: f32, y: f32| {
        let z = islands::terrain(seed, x, y);
        z > islands::SEA + 0.08
            && z < s.z + 0.32
            && in_chart(x, y)
            && !islands::solid(seed, x, y, s.z, 0.45)
            && !stands.iter().any(|v| v.blocks(x, y, s.z))
    };
    if !free(next.x, s.y) {
        next.x = s.x;
        next.vx = 0.;
    }
    if !free(next.x, next.y) {
        next.y = s.y;
        next.vy = 0.;
    }
    let bed = islands::terrain(seed, next.x, next.y);
    if input.jump() && !s.held && s.grounded() {
        next.vz = super::JUMP_SPEED;
    }
    next.vz -= super::GRAVITY * DT;
    next.z += next.vz * DT;
    next.held = input.jump();
    if next.z <= bed + 0.001 || (s.grounded() && next.vz <= 0. && next.z - bed < 0.3) {
        next.z = bed;
        next.vz = 0.;
        next.air = 0;
    } else {
        next.air = 1;
    }
    next
}

fn still(s: PitState) -> PitState {
    PitState {
        x: s.x,
        y: s.y,
        z: s.z,
        ..Default::default()
    }
}

/// A change in the ownership of one aircraft. Only the room commits these.
/// The display waits for a confirmed seat before beginning the climb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Claim(u8),
    Park(Stand),
    Recover(u8),
}

pub fn step(
    seed: u32,
    stands: &[Stand],
    state: &mut PitState,
    pilot: &mut Pilot,
    input: PitInput,
) -> Option<Change> {
    let result = advance(seed, stands, state, pilot, input.controls());
    *state = snap(*state);
    *pilot = Pilot::read(pilot.words());
    result
}

fn advance(
    seed: u32,
    stands: &[Stand],
    s: &mut PitState,
    p: &mut Pilot,
    input: PitInput,
) -> Option<Change> {
    let use_door = input.buttons & PitInput::INTERACT != 0;
    // A continuous hold can perform only one door operation, including
    // when the player keeps the button down through the whole climb.
    if !use_door {
        s.travel &= !super::living::USING;
    }
    let start = input.attack() && !s.held;
    let mut change = None;
    match p.phase {
        Phase::Walk => {
            *s = walk(seed, *s, input, stands);
            if !use_door {
                s.travel = 0;
            }
            if s.travel & super::living::USING != 0 {
                return None;
            }
            if let Some(v) = nearby(*s, stands).filter(|v| use_door && !v.occupied) {
                p.ticks += 1;
                if p.ticks >= HOLD {
                    *p = Pilot {
                        slot: v.slot,
                        phase: Phase::Boarding,
                        yaw: v.heading,
                        approach: [s.x - v.x, s.y - v.y],
                        ..Default::default()
                    };
                    *s = PitState {
                        x: v.x,
                        y: v.y,
                        z: v.z,
                        held: input.attack(),
                        travel: super::living::USING,
                        ..Default::default()
                    };
                    change = Some(Change::Claim(v.slot));
                }
            } else {
                p.ticks = 0;
            }
            return change;
        }
        Phase::Boarding => {
            p.ticks += 1;
            if p.ticks >= BOARD {
                p.phase = Phase::Cold;
                p.ticks = 0;
                p.approach = [0.; 2];
            }
        }
        Phase::Cold | Phase::Running => {
            p.ticks = if use_door
                && s.travel & super::living::USING == 0
                && p.exit_point(seed, *s, stands).is_some()
            {
                p.ticks + 1
            } else {
                0
            };
            if p.ticks >= HOLD {
                p.phase = Phase::Stopping;
                p.power = 0;
                p.ticks = 0;
                *s = still(*s);
            } else if p.phase == Phase::Cold {
                if start {
                    p.phase = Phase::Running;
                }
            } else {
                // The starter and fuel shutoff are different controls. Neither
                // can release the seat. A damaged engine needs a ground stop.
                if input.jump() && !s.grounded() {
                    p.systems.cut = true;
                } else if start && p.systems.damage == 0 {
                    p.systems.cut = false;
                }
                dynamics::fly(seed, stands, s, p, input);
            }
        }
        Phase::Stopping => {
            p.rpm = p.rpm.saturating_sub(5);
            p.systems.drive = p.systems.drive.saturating_sub(8);
            p.systems.impact = p.systems.impact.saturating_sub(5);
            if p.rpm == 0 {
                if let Some([x, y]) = p.exit_point(seed, *s, stands) {
                    p.phase = Phase::Exiting;
                    p.ticks = 0;
                    p.approach = [x - s.x, y - s.y];
                } else {
                    p.phase = Phase::Cold;
                }
            }
        }
        Phase::Exiting if p.exit_point(seed, *s, stands).is_none() => {
            // Retreat along the same path without releasing the aircraft.
            // One held interaction must not immediately start a second exit.
            p.phase = Phase::Boarding;
            p.ticks = BOARD.saturating_sub(p.ticks);
            s.travel |= super::living::USING;
        }
        Phase::Exiting => {
            p.ticks += 1;
            if p.ticks >= BOARD {
                let stand = p.vehicle(*s)?;
                change = Some(Change::Park(Stand {
                    occupied: false,
                    ..stand
                }));
                let [x, y] = stand.step();
                *s = PitState {
                    x,
                    y,
                    z: islands::terrain(seed, x, y),
                    travel: super::living::USING,
                    ..Default::default()
                };
                *p = Pilot::default();
                return change;
            }
        }
        Phase::Wreck => {
            contact::settle(seed, stands, s, p);
            p.ticks += 1;
            if p.ticks >= RESCUE {
                change = Some(Change::Recover(p.slot));
                *s = spawn(u32::from(p.slot));
                *p = Pilot::default();
                return change;
            }
        }
    }
    s.held = input.attack();
    change
}

#[cfg(test)]
mod tests;
