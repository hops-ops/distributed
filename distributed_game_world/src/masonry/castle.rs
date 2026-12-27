//! A castle that fills its room: curtain walls of big stones between round
//! towers. In the middle of each side is a way in, in line with the doors of
//! the room: a gatehouse, two posterns, and a breach where the wall came down.
//! A walk behind the battlements leads around, through all the towers.
//!
//! Lengths are in millimetres. A place at one of its sides is told by how far
//! along that it is, as seen from outside, how far in, and how high.
use super::{roll, Cells, Form, Frame, Hall, Material, Plan, Seat, V3};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};

mod curtain;
mod gate;
mod goods;
mod tower;
mod yard;
use tower::{Meets, Tower};

/// Length and depth (m).
pub const SIZE: [f32; 2] = [30., 30.];
/// The most that the ground may rise below it (m).
pub const DEPTH: f32 = 1.;

/// What all of it is built of.
const STONE: Material = Material::Limestone;
/// The paint of a finer and paler one, for what frames an opening or stands out.
const CARVED: u8 = 1;
const LONG: i16 = 30_000;
/// Levels of the highest ground, the upper end of the plinth and the wall walk.
const GRASS: i16 = 1000;
const PLINTH: i16 = 1960;
/// How high the band of carved stones over it is, and how far that stands out.
const BAND: i16 = 170;
const JUT: i16 = 100;
const WALK: i16 = 5500;
/// The course that the walk lies on.
const SLAB: i16 = 430;
/// From its edge to the middle of its walls, which the towers stand on.
const LINE: i16 = 2900;
/// The outer and the inner face of a wall.
const WALL: Span = [2200, 3600];
/// How much wider its foot is, on each side.
const BATTER: i16 = 250;
/// How far the walk reaches out over its faces.
const LEDGE: i16 = 200;
const RADIUS: i16 = 2600;

/// From one place to another one.
type Span = [i16; 2];
type V3I = [i16; 3];

/// Lays the pieces.
struct Works {
    plan: Plan,
    key: u32,
    rolls: u32,
}

pub fn castle(key: u32, on: Frame) -> Plan {
    let mut works = Works {
        plan: Plan::new(on),
        key,
        rolls: 0,
    };
    works.corners();
    works.gatehouse();
    for side in 1..4 {
        works.curtain(side);
    }
    works.yard();
    works.goods();
    works.plan
}

/// The ground that lies within its walls or below a tower (m). Grass grows up to
/// them from outside.
pub fn covers() -> Vec<[[f32; 2]; 2]> {
    let square = |middle: [i16; 2], half: [i16; 2]| {
        [-1, 1].map(|s| [0, 1].map(|k| 0.001 * f32::from(middle[k] + s * half[k])))
    };
    let wide = RADIUS + BATTER;
    let ends = [LINE, LONG - LINE];
    let towers = ends.map(|x| ends.map(|y| square([x, y], [wide; 2])));
    let walls = square([LONG / 2; 2], [LONG / 2 - WALL[0] + BATTER; 2]);
    let gate = [gate::BESIDE + gate::RADIUS, gate::RADIUS].map(|v| v + BATTER);
    let gate = square([LONG / 2, LINE], gate);
    towers.concat().into_iter().chain([walls, gate]).collect()
}

/// Heights of courses about so high: the largest stones at the foot, smaller
/// ones higher up, and a thin course now and then.
fn courses([from, to]: Span, about: i16) -> Vec<Span> {
    let all = f32::from(to - from);
    let count = (all / f32::from(about)).round().max(1.) as u16;
    let mut sum = 0.;
    let mut levels = vec![0.];
    for i in 0..count {
        let thin = if count > 4 && i % 4 == 2 { 0.6 } else { 1. };
        sum += thin * (1.25 - 0.5 * f32::from(i) / f32::from(count));
        levels.push(sum);
    }
    let level = |v: f32| from + (all * v / sum).round() as i16;
    let pairs = levels.windows(2);
    pairs.map(|v| [level(v[0]), level(v[1])]).collect()
}

/// The courses between the plinth with its band and the walk.
fn body() -> Vec<Span> {
    courses([PLINTH + BAND, WALK - SLAB], 455)
}

/// How much further out than the wall above it the plinth is at a level.
fn batter(z: i16) -> i16 {
    let left = f32::from(PLINTH - z.clamp(GRASS, PLINTH)) / f32::from(PLINTH - GRASS);
    (f32::from(BATTER) * left) as i16
}

fn quarter(turns: usize) -> Frame {
    let (s, c) = (0.5 * FRAC_PI_2 * turns as f32).sin_cos();
    Frame {
        at: [0.; 3],
        turn: [0., 0., s, c],
    }
}

/// The lattice of a side: x along it, y in, z up.
fn side_of(side: usize) -> Frame {
    let far = SIZE[0];
    let at = [[0., 0.], [far, 0.], [far, far], [0., far]][side];
    Frame {
        at: [at[0], at[1], 0.],
        ..quarter(side)
    }
}

impl Works {
    fn roll(&mut self, from: i16, to: i16) -> i16 {
        from + (self.chance() * f32::from(to + 1 - from)) as i16
    }

    fn chance(&mut self) -> f32 {
        self.rolls += 1;
        roll(self.key, self.rolls)
    }

    /// A lattice on that of the castle.
    fn frame(&mut self, frame: Frame) -> u16 {
        self.plan.frames.push(frame.on(&self.plan.frames[0]));
        (self.plan.frames.len() - 1) as u16
    }

    fn put(&mut self, seat: Seat) {
        self.plan.seats.push(seat);
    }

    /// A block at a side, on the lattice of the castle.
    fn block(&self, side: usize, [u, v, z]: [Span; 3], material: Material) -> Seat {
        let turned = |[a, b]: Span| [LONG - b, LONG - a];
        let (x, y) = match side {
            0 => (u, v),
            1 => (turned(v), u),
            2 => (turned(u), turned(v)),
            _ => (v, turned(u)),
        };
        let all = [x, y, z];
        Seat::new(all.map(|s| s[0]), all.map(|s| s[1] - s[0]), material)
    }

    /// A lattice whose z looks from the axis of a hub to an angle around it. Its y
    /// is up, or down.
    fn toward(&mut self, hub: &Frame, angle: f32, up: bool) -> u16 {
        let (s, c) = (0.5 * angle).sin_cos();
        let around = Frame {
            at: [0.; 3],
            turn: [0., 0., s, c],
        };
        let upright = Frame {
            at: [0.; 3],
            turn: if up { [0.5; 4] } else { [0.5, -0.5, 0.5, -0.5] },
        };
        self.frame(upright.on(&around).on(hub))
    }

    /// A stone of a ring around the z axis of a hub, between two angles, two
    /// radii and two heights. Its outer face leans in as it goes up by a part
    /// of its radius, or out if that is less than 0.
    fn arc(
        &mut self,
        hub: &Frame,
        [from, to]: [f32; 2],
        [within, without]: Span,
        [low, high]: Span,
        lean: f32,
    ) -> Seat {
        let half = 0.5 * (to - from);
        // The wider end comes first.
        let up = lean >= 0.;
        let frame = self.toward(hub, 0.5 * (from + to), up);
        let foot = (f32::from(within) * half.cos()).round() as i16;
        let wide = (2. * f32::from(without) * half.sin()).round() as i16;
        let size = [wide, high - low, without - foot];
        Seat::new([-wide / 2, if up { low } else { -high }, foot], size, STONE)
            .on(frame)
            .form(Form::Arc {
                half,
                inner: f32::from(within) / f32::from(without),
                lean: lean.abs(),
            })
    }

    /// Take out of a stone what is in the way of another one. Nothing if
    /// hardly any of it is left.
    fn cut(&self, seat: Seat, out: impl Fn(V3) -> bool) -> Option<Seat> {
        let mut cells = Cells::default();
        for i in (0..seat.volume()).filter(|&i| !out(seat.middle(i))) {
            cells.put(i);
        }
        (cells.count() >= super::strike::gravel(&seat)).then_some(Seat { cells, ..seat })
    }

    /// The stones of a course between two places, none of which ends right above
    /// the end of one below.
    fn bond(&mut self, [from, to]: Span, [short, long]: Span, below: &[i16]) -> Vec<Span> {
        let mut out = Vec::new();
        let mut at = from;
        while at < to {
            let left = to - at;
            let mut size = left;
            if left > long {
                // Nor is the last one too short.
                let most = if left < 2 * short {
                    left / 2
                } else {
                    long.min(left - short)
                };
                for _ in 0..8 {
                    size = self.roll(short.min(most), most);
                    if below.iter().all(|&e| (e - at - size).abs() > 150) {
                        break;
                    }
                }
            }
            out.push([at, at + size]);
            at += size;
        }
        out
    }
}

/// What is left of a span between some holes in it.
fn between([from, to]: Span, holes: &mut [Span]) -> Vec<Span> {
    holes.sort_unstable();
    let mut out = Vec::new();
    let mut at = from;
    for &[a, b] in holes.iter() {
        if a > at {
            out.push([at, a.min(to)]);
        }
        at = at.max(b);
    }
    out.push([at, to]);
    out.retain(|[a, b]| b - a > 40);
    out
}
