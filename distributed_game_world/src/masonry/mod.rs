//! Things built of pieces that break. A piece is made of voxels of one
//! material and sits in its seat on a lattice. A roof has a lattice of its own,
//! which is turned. Where two pieces touch, a joint of mortar or of pegs holds
//! them. A wall that stands and a part of it that falls are both a
//! [`Cluster`]: some pieces and the joints between them.
//!
//! Lengths are in metres, z is up, and strengths are in SI units.
use crate::variation;
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod building;
mod burst;
pub mod camp;
mod castle;
mod contact;
pub mod cottage;
pub mod daylight;
mod furniture;
mod goods;
mod house;
mod load;
mod material;
mod pillow;
mod relief;
mod seat;
mod shop;
mod strike;
mod temple;
mod ties;
mod touch;
mod village;
pub mod wall;
pub mod wire;
mod workshop;
pub use building::Building;
pub use burst::Burst;
pub use contact::Joint;
pub use house::House;
pub use load::Load;
pub use material::{
    Bond, Breaks, Material, Traits, BARK, BURNING, CLAD, COAT, COATED, FIRED, LATHED, MORTAR,
    VESSEL,
};
pub use relief::{Relief, AROUND, UP};
pub use seat::{Cells, Form, Seat, DRUM, FLUTE};
pub use strike::{closest, Blow};
pub use ties::{ties, Rod, Tie};
pub use touch::{Hold, Touch};
pub use village::{Fence, Gate, Steps, StepsKind, Village};

pub type V3 = [f32; 3];

/// Edge of a voxel of a rough stone (m).
pub const CELL: f32 = 0.07;
/// The most voxels in a piece.
pub const MOST: usize = 256;
/// The partner in a joint with the ground.
pub const GROUND: u16 = u16::MAX;

/// Where a lattice or anything on it lies: turned about the origin first, by a
/// unit quaternion, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: V3,
    pub turn: [f32; 4],
}

impl Frame {
    pub const fn level(at: V3) -> Self {
        Self {
            at,
            turn: [0., 0., 0., 1.],
        }
    }

    pub fn place(&self, p: V3) -> V3 {
        let ([a, b, c], [x, y, z]) = (self.at, turned(self.turn, p));
        [a + x, b + y, c + z]
    }

    /// Where [`Frame::place`] took a point from.
    pub fn find(&self, p: V3) -> V3 {
        let ([x, y, z, w], [a, b, c]) = (self.turn, self.at);
        turned([-x, -y, -z, w], [p[0] - a, p[1] - b, p[2] - c])
    }

    /// This one, carried along by another.
    pub fn on(&self, other: &Self) -> Self {
        let ([a, b, c, d], [x, y, z, w]) = (other.turn, self.turn);
        Self {
            at: other.place(self.at),
            turn: [
                d * x + a * w + b * z - c * y,
                d * y - a * z + b * w + c * x,
                d * z + a * y - b * x + c * w,
                d * w - a * x - b * y - c * z,
            ],
        }
    }

    /// The upright box around a box in this frame.
    fn around(&self, [lo, hi]: [V3; 2]) -> [V3; 2] {
        let middle = self.place(std::array::from_fn(|k| 0.5 * (lo[k] + hi[k])));
        let mut half = [0.; 3];
        for k in 0..3 {
            let mut edge = [0.; 3];
            edge[k] = 0.5 * (hi[k] - lo[k]);
            for (half, edge) in half.iter_mut().zip(turned(self.turn, edge)) {
                *half += edge.abs();
            }
        }
        [-1., 1.].map(|s| std::array::from_fn(|k| middle[k] + s * half[k]))
    }
}

/// A turn about an axis.
fn about(axis: usize, by: f32) -> [f32; 4] {
    let mut turn = [0., 0., 0., (0.5 * by).cos()];
    turn[axis] = (0.5 * by).sin();
    turn
}

/// The turn that brings the z of a lattice to one direction and its y to another
/// one, which is square to it.
fn facing(y: V3, z: V3) -> [f32; 4] {
    let x = cross(y, z);
    // As a rotation matrix with these for its columns.
    let trace = x[0] + y[1] + z[2];
    let [a, b, c, d] = [
        1. + x[0] - y[1] - z[2],
        1. - x[0] + y[1] - z[2],
        1. - x[0] - y[1] + z[2],
        1. + trace,
    ];
    let most = a.max(b).max(c).max(d);
    let [p, q, r] = [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
    let [u, v, w] = [y[0] + x[1], z[0] + x[2], z[1] + y[2]];
    let turn = if most == d {
        [p, q, r, d]
    } else if most == a {
        [a, u, v, p]
    } else if most == b {
        [u, b, w, q]
    } else {
        [v, w, c, r]
    };
    let long = 2. * most.sqrt();
    turn.map(|v| v / long)
}

/// What is built, before anything happened to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The lattices.
    pub frames: Vec<Frame>,
    /// Those of them that stand on the ground, which lies below their level 0:
    /// one for each building.
    pub ground: Vec<u16>,
    pub seats: Vec<Seat>,
    /// The rooms between its walls that a roof keeps dry.
    pub halls: Vec<Hall>,
}

/// A room (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hall {
    /// Which of [`Plan::frames`] it is on.
    pub frame: u16,
    pub from: [i16; 3],
    pub to: [i16; 3],
    /// How steeply its ceiling rises from `to` toward the middle of its longer
    /// axis: 0 is level and 1 an eighth of a turn.
    pub pitch: f32,
    /// What parts its two storeys, if it has those: from the ceiling of the lower one to the
    /// floor of the upper one.
    pub between: Option<[i16; 2]>,
    /// A second room in front of it, as corners along x and y. It is as high, and its ceiling
    /// rises from its sides.
    pub ahead: Option<[[i16; 2]; 2]>,
}

impl Hall {
    /// Whether a place is in it (m).
    pub fn holds(&self, p: V3) -> bool {
        let p = p.map(|v| v * 1e3);
        let [low, high] = [self.from, self.to].map(|v| f32::from(v[2]));
        let holds = |[from, to]: [[i16; 2]; 2], k: usize| {
            let within = |k: usize| (p[k] - f32::from(from[k])).min(f32::from(to[k]) - p[k]);
            let rise = self.pitch * within(k);
            within(0) > 0. && within(1) > 0. && (low - 100. ..high + rise).contains(&p[2])
        };
        let [[x, y, _], [to, far, _]] = [self.from, self.to];
        holds([[x, y], [to, far]], usize::from(to - x > far - y))
            || self.ahead.is_some_and(|area| holds(area, 0))
    }
}

impl Plan {
    /// One with nothing on it yet.
    pub fn new(on: Frame) -> Self {
        Self {
            frames: vec![on],
            ground: vec![0],
            seats: Vec::new(),
            halls: Vec::new(),
        }
    }

    /// Some of it alone, whose first seat is number 0 there.
    pub fn only(&self, seats: impl IntoIterator<Item = u16>) -> Self {
        let seats = seats.into_iter().map(|seat| self.seats[usize::from(seat)]);
        Self {
            seats: seats.collect(),
            ..self.clone()
        }
    }

    /// Put another building beside this one.
    pub fn join(&mut self, other: Self) {
        let first = self.frames.len() as u16;
        self.frames.extend(other.frames);
        self.ground.extend(other.ground.iter().map(|on| first + on));
        self.seats
            .extend(other.seats.into_iter().map(|s| s.on(first + s.frame)));
        self.halls.extend(other.halls.into_iter().map(|hall| Hall {
            frame: first + hall.frame,
            ..hall
        }));
    }

    /// How many lattices and seats it has. For [`Self::cut`].
    pub fn size(&self) -> [usize; 2] {
        [self.frames.len(), self.seats.len()]
    }

    /// Forget all that came after it had this size.
    pub fn cut(&mut self, [frames, seats]: [usize; 2]) {
        self.frames.truncate(frames);
        self.seats.truncate(seats);
        self.ground.retain(|on| usize::from(*on) < frames);
        self.halls.retain(|hall| usize::from(hall.frame) < frames);
    }

    /// From where to where a hall is in the room, and another one in front of it (m).
    pub fn ends(&self, hall: &Hall) -> impl Iterator<Item = [V3; 2]> + '_ {
        let on = &self.frames[usize::from(hall.frame)];
        let ([_, _, low], [_, _, high]) = (hall.from, hall.to);
        let ahead = hall
            .ahead
            .map(|[[x, y], [to, far]]| [[x, y, low], [to, far, high]]);
        [[hall.from, hall.to]].into_iter().chain(ahead).map(|ends| {
            let [p, q] = ends.map(|p| on.place(p.map(|v| f32::from(v) * 1e-3)));
            [f32::min, f32::max].map(|end| std::array::from_fn(|k| end(p[k], q[k])))
        })
    }

    /// The heights of what parts its two storeys (m).
    pub fn between(&self, hall: &Hall) -> Option<[f32; 2]> {
        let on = &self.frames[usize::from(hall.frame)];
        let high = |z: i16| on.place([0., 0., 1e-3 * f32::from(z)])[2];
        Some(hall.between?.map(high))
    }

    /// Whether a place in the room is in one of the halls.
    pub fn shelters(&self, at: V3) -> bool {
        self.halls
            .iter()
            .any(|hall| hall.holds(self.frames[usize::from(hall.frame)].find(at)))
    }

    /// Whether a seat lies on the ground.
    pub fn is_lowest(&self, seat: &Seat) -> bool {
        seat.at[2] <= 0 && self.ground.contains(&seat.frame)
    }

    /// Build it the other way round on its lot, which is `wide` along x (mm). Its lattices are
    /// no mirrors, but what is on them changes sides, so what is written can still be read.
    fn mirror(&mut self, wide: i16) {
        for frame in &mut self.frames[1..] {
            let ([x, _, _], [_, y, z, _]) = (&mut frame.at, &mut frame.turn);
            (*x, *y, *z) = (1e-3 * f32::from(wide) - *x, -*y, -*z);
        }
        for seat in &mut self.seats {
            let wide = if seat.frame == 0 { wide } else { 0 };
            *seat = seat.mirrored(wide);
        }
        for hall in &mut self.halls {
            (hall.from[0], hall.to[0]) = (wide - hall.to[0], wide - hall.from[0]);
            if let Some([from, to]) = &mut hall.ahead {
                (from[0], to[0]) = (wide - to[0], wide - from[0]);
            }
        }
    }

    /// All of it, carried along by a lattice.
    fn moved(mut self, on: &Frame) -> Self {
        for frame in &mut self.frames {
            *frame = frame.on(on);
        }
        self
    }

    /// Another lattice, on the first one: its number.
    fn lattice(&mut self, frame: Frame) -> u16 {
        self.frames.push(frame.on(&self.frames[0]));
        self.frames.len() as u16 - 1
    }

    pub fn frame(&self, piece: &Piece) -> &Frame {
        &self.frames[usize::from(self.seats[usize::from(piece.seat)].frame)]
    }

    /// Each two of some seats that may touch, by their places in the list, the
    /// later one first. That is one from the `first` one on.
    fn meet(&self, seats: &[u16], first: usize, mut met: impl FnMut(u16, u16)) {
        let wide = |&seat: &u16| {
            let [lo, hi] = self.box_of(&self.seats[usize::from(seat)]);
            [lo.map(|v| v - NEAR), hi.map(|v| v + NEAR)]
        };
        let Some([from, to]) = seats[first..].iter().map(wide).reduce(union) else {
            return;
        };
        // Which are near each place, on a coarse grid of the room.
        const COARSE: f32 = 0.6;
        let mut near: HashMap<[i32; 3], Vec<u16>> = HashMap::new();
        let mut there = Vec::new();
        for (me, &seat) in seats.iter().enumerate() {
            let [lo, hi] = wide(&seat);
            let close = |k: usize| lo[k] < to[k] && from[k] < hi[k];
            if me < first && !(0..3).all(close) {
                continue;
            }
            let [lo, hi] = [lo, hi].map(|p| p.map(|v| (v / COARSE).floor() as i32));
            there.clear();
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        let all = near.entry([x, y, z]).or_default();
                        if me >= first {
                            there.extend_from_slice(all);
                        }
                        all.push(me as u16);
                    }
                }
            }
            there.sort_unstable();
            there.dedup();
            there.iter().for_each(|&other| met(me as u16, other));
        }
    }

    /// Where some of its seats burn: the middle of each fire, and how far it
    /// reaches. Logs within a hand's width of each other are one.
    pub fn fires<'a>(&self, seats: impl IntoIterator<Item = &'a Seat>) -> Vec<(V3, f32)> {
        const HAND: f32 = 0.1;
        let mut fires: Vec<[V3; 2]> = Vec::new();
        for seat in seats.into_iter().filter(|seat| seat.burns()) {
            let [lo, hi] = self.box_of(seat);
            let near = |[a, b]: &&mut [V3; 2]| {
                (0..3).all(|k| a[k] <= hi[k] + HAND && b[k] >= lo[k] - HAND)
            };
            match fires.iter_mut().find(near) {
                Some([a, b]) => {
                    *a = std::array::from_fn(|k| a[k].min(lo[k]));
                    *b = std::array::from_fn(|k| b[k].max(hi[k]));
                }
                None => fires.push([lo, hi]),
            }
        }
        let middle = |[a, b]: [V3; 2]| {
            let wide = 0.25 * (b[0] - a[0] + b[1] - a[1]);
            (std::array::from_fn(|k| 0.5 * (a[k] + b[k])), wide)
        };
        fires.into_iter().map(middle).collect()
    }

    /// For each seat all those that touch it, or have a joint of 2 mm between them.
    pub fn neighbours(&self) -> Vec<Vec<u16>> {
        let mut all = Vec::new();
        self.join_neighbours(&mut all);
        all
    }

    /// The same for the seats that came after the first ones, which `all` has.
    pub fn join_neighbours(&self, all: &mut Vec<Vec<u16>>) {
        let first = all.len();
        all.resize(self.seats.len(), Vec::new());
        let seats: Vec<_> = (0..self.seats.len() as u16).collect();
        self.meet(&seats, first, |a, b| {
            let [s, t] = [a, b].map(|i| &self.seats[usize::from(i)]);
            if contact::near(self, s, t, 2) {
                all[usize::from(a)].push(b);
                all[usize::from(b)].push(a);
            }
        });
    }

    /// The upright box around a seat.
    pub fn box_of(&self, seat: &Seat) -> [V3; 2] {
        let ends = seat.ends().map(|p| p.map(|v| f32::from(v) * 1e-3));
        self.frames[usize::from(seat.frame)].around(ends)
    }

    /// Where one of the axes of a seat's lattice points.
    fn along(&self, seat: &Seat, axis: usize) -> V3 {
        let mut side = [0.; 3];
        side[axis] = 1.;
        turned(self.frames[usize::from(seat.frame)].turn, side)
    }

    pub fn whole(&self, seat: u16) -> Piece {
        Piece {
            seat,
            cells: self.seats[usize::from(seat)].cells,
        }
    }

    /// Everything in its seat, and joined.
    pub fn built(&self) -> Cluster {
        let whole = (0..self.seats.len() as u16).map(|seat| self.whole(seat));
        Cluster::of(self, whole.collect(), BTreeSet::new())
    }
}

/// A stone, or what is left of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Piece {
    pub seat: u16,
    pub cells: Cells,
}

impl Piece {
    pub fn seat<'a>(&self, plan: &'a Plan) -> &'a Seat {
        &plan.seats[usize::from(self.seat)]
    }

    pub fn mass(&self, plan: &Plan) -> f32 {
        self.cells.count() as f32 * self.seat(plan).weight()
    }

    /// Its centre of mass, as it was built.
    pub fn center(&self, plan: &Plan) -> V3 {
        let seat = self.seat(plan);
        if self.cells.count() == seat.volume() {
            return plan.frame(self).place(seat.center());
        }
        let mut sum = [0.; 3];
        for i in self.cells.iter() {
            for (sum, v) in sum.iter_mut().zip(seat.middle(i)) {
                *sum += v;
            }
        }
        let n = self.cells.count().max(1) as f32;
        plan.frame(self).place(sum.map(|v| v / n))
    }

    /// The box around its voxels, on its lattice (m).
    pub fn bounds(&self, plan: &Plan) -> [V3; 2] {
        let seat = self.seat(plan);
        let all = [[0; 3], seat.grid];
        if self.cells.count() == seat.volume() {
            return around(seat, all);
        }
        let some = self.within(seat, all);
        some.map_or([[0.; 3]; 2], |(ends, _)| around(seat, ends))
    }

    /// How far its voxels reach in some of its grid, and how many there are.
    fn within(&self, seat: &Seat, [from, to]: [[u8; 3]; 2]) -> Option<([[u8; 3]; 2], usize)> {
        let (mut lo, mut hi, mut count) = (to, from, 0);
        for z in from[2]..to[2] {
            for y in from[1]..to[1] {
                for x in from[0]..to[0] {
                    if self.cells.has(seat.index([x, y, z])) {
                        count += 1;
                        for (k, v) in [x, y, z].into_iter().enumerate() {
                            lo[k] = lo[k].min(v);
                            hi[k] = hi[k].max(v + 1);
                        }
                    }
                }
            }
        }
        (count > 0).then_some(([lo, hi], count))
    }

    /// The boxes that it fills, on its lattice (m). Where a hole goes through
    /// it that something could fit in, no box covers that.
    pub fn blocks(&self, plan: &Plan) -> Vec<[V3; 2]> {
        let seat = self.seat(plan);
        let blocks = self.filled(seat).into_iter();
        blocks.map(|ends| around(seat, ends)).collect()
    }

    /// The four corners of each side of those boxes, bent like it is, in the room.
    /// The last one is across from the first.
    pub fn sides(&self, plan: &Plan) -> Vec<[V3; 4]> {
        let (seat, frame) = (self.seat(plan), plan.frame(self));
        let blocks = self.filled(seat).into_iter();
        let sides = blocks.flat_map(|ends| (0..6).map(move |side| (ends, side)));
        let corners = sides.map(|(ends, side)| {
            let axis = side / 2;
            std::array::from_fn(|i| {
                let mut at = ends[side % 2];
                at[(axis + 1) % 3] = ends[i & 1][(axis + 1) % 3];
                at[(axis + 2) % 3] = ends[i >> 1][(axis + 2) % 3];
                frame.place(seat.point(at.map(f32::from)))
            })
        });
        corners.collect()
    }

    /// Those boxes in voxels.
    fn filled(&self, seat: &Seat) -> Vec<[[u8; 3]; 2]> {
        let cell = seat.cell();
        let mut out = Vec::new();
        let mut open = vec![[[0; 3], seat.grid]];
        while let Some(part) = open.pop() {
            let Some((ends, count)) = self.within(seat, part) else {
                continue;
            };
            let [lo, hi] = ends;
            let size: V3 = std::array::from_fn(|k| f32::from(hi[k] - lo[k]) * cell[k]);
            let voxels: usize = (0..3).map(|k| usize::from(hi[k] - lo[k])).product();
            let thin = size.iter().copied().fold(f32::MAX, f32::min);
            let gone = (voxels - count) as f32 * cell.iter().product::<f32>() / thin;
            // What is round is cut into slices, which are closer to it.
            let round = seat.form.is_round();
            let slice = seat.grid[0].div_ceil(3);
            let long = if round && hi[0] - lo[0] > slice {
                Some((0, slice))
            } else if gone > HOLE {
                let k = (0..3)
                    .filter(|&k| hi[k] - lo[k] > 1)
                    .max_by(|&a, &b| size[a].total_cmp(&size[b]));
                k.map(|k| (k, (hi[k] - lo[k]) / 2))
            } else {
                None
            };
            let Some((k, first)) = long else {
                out.push(ends);
                continue;
            };
            let (mut left, mut right) = (ends, ends);
            left[1][k] = lo[k] + first;
            right[0][k] = lo[k] + first;
            open.extend([left, right]);
        }
        out
    }

    /// Corners that hold what is left of it, on its lattice (m), if it is bent
    /// and so no box is like it.
    pub fn hull(&self, plan: &Plan) -> Option<Vec<V3>> {
        let seat = self.seat(plan);
        if seat.form.is_box() {
            return None;
        }
        let whole = self.cells.count() == seat.volume();
        let holds = |c: &[u8; 3]| {
            if whole {
                // Those within one of its layers hold nothing.
                return (0..2).any(|k| c[k] == 0 || c[k] == seat.grid[k]);
            }
            (0..8).any(|n| {
                let v: [u8; 3] = std::array::from_fn(|k| c[k].wrapping_sub(n >> k & 1));
                (0..3).all(|k| v[k] < seat.grid[k]) && self.cells.has(seat.index(v))
            })
        };
        let [nx, ny, nz] = seat.grid;
        let corners = (0..=nz).flat_map(|z| (0..=ny).map(move |y| (y, z)));
        let corners = corners.flat_map(|(y, z)| (0..=nx).map(move |x| [x, y, z]));
        let corners = corners.filter(holds).map(|c| seat.point(c.map(f32::from)));
        let corners: Vec<_> = corners.collect();
        // Those that reach the farthest 24 ways are enough.
        let farthest = |i: usize| {
            let turn = std::f32::consts::TAU / 12. * ((i / 2) as f32 + 0.5);
            let way = [turn.cos(), turn.sin(), [1., -1.][i % 2]];
            let far = |p: &V3| -> f32 {
                let part = |k: usize| way[k] * p[k] / f32::from(seat.size[k]);
                (0..3).map(part).sum()
            };
            (0..corners.len()).max_by(|&a, &b| far(&corners[a]).total_cmp(&far(&corners[b])))
        };
        let mut few: Vec<_> = (0..24).filter_map(farthest).collect();
        few.sort_unstable();
        few.dedup();
        Some(few.into_iter().map(|i| corners[i]).collect())
    }

    /// Upright boxes that hold it after `moved` took it from where it was
    /// built.
    pub fn boxes(&self, plan: &Plan, moved: &Frame) -> Vec<[V3; 2]> {
        let frame = plan.frame(self).on(moved);
        let boxes = |block| upright(&frame, block);
        self.blocks(plan).into_iter().flat_map(boxes).collect()
    }
}

/// Upright boxes that hold a box in a frame. One that lies askew is held by many
/// short ones.
fn upright(frame: &Frame, [lo, hi]: [V3; 2]) -> Vec<[V3; 2]> {
    let count: [usize; 3] = std::array::from_fn(|k| {
        let mut side = [0.; 3];
        side[k] = 1.;
        // Whether it still runs along one of the room's.
        if turned(frame.turn, side).iter().any(|v| v.abs() > 0.999) {
            1
        } else {
            ((hi[k] - lo[k]) / SHORT).ceil().max(1.) as usize
        }
    });
    let part = |i: usize| {
        let of = [
            i % count[0],
            i / count[0] % count[1],
            i / (count[0] * count[1]),
        ];
        let edge = |side: usize| -> V3 {
            std::array::from_fn(|k| {
                lo[k] + (hi[k] - lo[k]) * (of[k] + side) as f32 / count[k] as f32
            })
        };
        let [lo, hi] = frame.around([edge(0), edge(1)]);
        [lo.map(|v| v - HAIR), hi.map(|v| v + HAIR)]
    };
    (0..count.iter().product()).map(part).collect()
}

/// What stands, to something that runs into it: whole pieces that are one block
/// together, or a piece that is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Firm {
    Block {
        frame: u16,
        material: Material,
        ends: [[i16; 3]; 2],
    },
    Piece(Piece),
}

impl Firm {
    /// A wall is a few of these, not thousands of bricks.
    pub fn of<'a>(plan: &Plan, pieces: impl IntoIterator<Item = &'a Piece>) -> Vec<Self> {
        let (mut blocks, mut out) = (Vec::new(), Vec::new());
        for piece in pieces {
            let seat = piece.seat(plan);
            let solid = seat.form.is_box() && !matches!(seat.form, Form::Rolled(_));
            if solid && piece.cells.count() == seat.volume() {
                blocks.push(((seat.frame, seat.material), seat.ends()));
            } else {
                out.push(Self::Piece(*piece));
            }
        }
        for k in 0..3 {
            let [i, j] = [(k + 1) % 3, (k + 2) % 3];
            // In rows along k, of what is as wide and as high.
            let row = |&(of, [lo, hi]): &((u16, Material), [[i16; 3]; 2])| {
                (of, [lo[i], hi[i], lo[j], hi[j]])
            };
            blocks.sort_unstable_by_key(|b| (row(b), b.1[0][k]));
            blocks.dedup_by(|next, last| {
                let one = row(next) == row(last) && next.1[0][k] <= last.1[1][k] + 1;
                if one {
                    last.1[1][k] = last.1[1][k].max(next.1[1][k]);
                }
                one
            });
        }
        out.extend(
            blocks
                .into_iter()
                .map(|((frame, material), ends)| Self::Block {
                    frame,
                    material,
                    ends,
                }),
        );
        out
    }

    /// Upright boxes that hold it.
    pub fn boxes(&self, plan: &Plan) -> Vec<[V3; 2]> {
        match self {
            Self::Piece(piece) => piece.boxes(plan, &Frame::level([0.; 3])),
            Self::Block { frame, ends, .. } => {
                let ends = ends.map(|p| p.map(|v| f32::from(v) * 1e-3));
                upright(&plan.frames[usize::from(*frame)], ends)
            }
        }
    }
}

/// Boxes overlap this far (m), so that nothing slips between two of them.
const HAIR: f32 = 5e-5;
/// The longest box that may lie askew (m).
const SHORT: f32 = 4.5 * CELL;
/// The largest gap that a box around some voxels may cover (m²).
const HOLE: f32 = 0.03;

/// The box around some voxels of a seat, on its lattice (m).
fn around(seat: &Seat, [lo, hi]: [[u8; 3]; 2]) -> [V3; 2] {
    let at = |i: usize| -> V3 {
        std::array::from_fn(|k| {
            let part = (i / 3_usize.pow(k as u32) % 3) as f32 * 0.5;
            f32::from(lo[k]) + f32::from(hi[k] - lo[k]) * part
        })
    };
    if seat.form.is_box() {
        return [seat.point(at(0)), seat.point(at(26))];
    }
    // What is bent reaches as far as its corners or the middles of its sides.
    let points = (0..27).map(|i| seat.point(at(i)));
    points.fold([[f32::MAX; 3], [f32::MIN; 3]], |[a, b], p| {
        [
            std::array::from_fn(|k| a[k].min(p[k])),
            std::array::from_fn(|k| b[k].max(p[k])),
        ]
    })
}

/// Pieces held together, and what has parted between them.
#[derive(Clone, Debug, Default)]
pub struct Cluster {
    pub pieces: Vec<Piece>,
    pub joints: Vec<Joint>,
    /// Pairs of seats between which the mortar is gone.
    pub parted: BTreeSet<[u16; 2]>,
    /// Where something changed since its weight was last found to hold.
    pub shaken: Vec<V3>,
    /// Pairs of pieces that [`Self::join`] has not looked at, the next one last, until
    /// it is done, and what blows had left of the joints.
    waits: Option<Vec<[u16; 2]>>,
    tired: BTreeMap<[u16; 2], i16>,
}

/// Pieces that are further apart than this do not touch (m).
const NEAR: f32 = 0.5 * CELL;

fn pair(a: u16, b: u16) -> [u16; 2] {
    [a.min(b), a.max(b)]
}

/// The first of those that something hangs together with, by who hangs on whom.
fn find(root: &mut [usize], mut i: usize) -> usize {
    while root[i] != i {
        root[i] = root[root[i]];
        i = root[i];
    }
    i
}

/// Each two pieces that may touch, one of them from the `first` one on, by their places.
/// One after the other, each piece feels for all others at once.
fn pairs(
    plan: &Plan,
    pieces: &[Piece],
    parted: &BTreeSet<[u16; 2]>,
    first: usize,
) -> Vec<[u16; 2]> {
    let seats: Vec<_> = pieces.iter().map(|p| p.seat).collect();
    let both = |of: [u16; 2]| of.map(|p| &pieces[usize::from(p)]);
    let mut out = Vec::new();
    plan.meet(&seats, first, |me, other| {
        let of = both([me, other]);
        let [a, b] = of.map(|p| p.seat(plan));
        if contact::near(plan, a, b, contact::FLUSH)
            && !parted.contains(&pair(of[0].seat, of[1].seat))
        {
            out.push([me, other]);
        }
    });
    out.sort_by_key(|&of| of[contact::feels(plan, both(of))]);
    out
}

impl Cluster {
    /// Pieces in their seats, joined to each other but where that has `parted`.
    pub fn of(plan: &Plan, pieces: Vec<Piece>, parted: BTreeSet<[u16; 2]>) -> Self {
        let mut all = Self::begun(plan, pieces, parted);
        all.join(plan, usize::MAX);
        all
    }

    /// The same, but [`Self::join`] is still to find the joints. Until then all that
    /// can be asked is what stands where, and what to save.
    pub fn begun(plan: &Plan, pieces: Vec<Piece>, parted: BTreeSet<[u16; 2]>) -> Self {
        let waits = pairs(plan, &pieces, &parted, 0);
        Self {
            pieces,
            parted,
            waits: Some(waits),
            ..Self::default()
        }
    }

    /// More pieces stand there, and are joined to what they touch.
    pub(super) fn add(&mut self, plan: &Plan, pieces: impl IntoIterator<Item = Piece>) {
        let (first, had) = (self.pieces.len(), self.joints.len());
        self.pieces.extend(pieces);
        let mut felt = contact::Felt::default();
        for of in pairs(plan, &self.pieces, &self.parted, first) {
            let both = of.map(|p| &self.pieces[usize::from(p)]);
            self.joints
                .extend(contact::between(plan, both, of, &mut felt));
        }
        for (me, piece) in self.pieces.iter().enumerate().skip(first) {
            self.joints.extend(contact::ground(plan, piece, me as u16));
        }
        let new: Vec<_> = self.joints[had..].iter().map(|j| j.center).collect();
        new.into_iter().for_each(|at| self.shake(at));
    }

    /// Look at more pairs of pieces until so many spots on their outsides are felt
    /// out, and tell whether that was the last of them.
    pub fn join(&mut self, plan: &Plan, most: usize) -> bool {
        let Some(waits) = &mut self.waits else {
            return false;
        };
        let mut felt = contact::Felt::default();
        // Two blocks of one lattice take about as long as that many spots.
        const FLUSH: usize = 10;
        let mut pairs = 0;
        while felt.spots + FLUSH * pairs < most {
            let Some(of) = waits.pop() else {
                break;
            };
            pairs += 1;
            let both = of.map(|p| &self.pieces[usize::from(p)]);
            self.joints
                .extend(contact::between(plan, both, of, &mut felt));
        }
        if !waits.is_empty() {
            return false;
        }
        self.waits = None;
        self.joints.sort_by_key(|joint| joint.of);
        for (me, piece) in self.pieces.iter().enumerate() {
            if !self.parted.contains(&pair(piece.seat, GROUND)) {
                self.joints.extend(contact::ground(plan, piece, me as u16));
            }
        }
        let worn = std::mem::take(&mut self.tired);
        self.wear(&worn);
        true
    }

    /// Whether [`Self::join`] is not done.
    pub fn waits(&self) -> bool {
        self.waits.is_some()
    }

    /// Remember that a joint is gone.
    fn part(&mut self, joint: usize) {
        let joint = self.joints.swap_remove(joint);
        self.shake(joint.center);
        self.parted.insert(self.seats(&joint));
    }

    fn seats(&self, joint: &Joint) -> [u16; 2] {
        let seat = |p: u16| self.pieces.get(usize::from(p)).map_or(GROUND, |p| p.seat);
        pair(seat(joint.of[0]), seat(joint.of[1]))
    }

    /// What to tell [`Self::of`] to get the same again. Half a stone may still
    /// hold where the other half has parted, and must not lose its hold.
    pub fn gaps(&self) -> BTreeSet<[u16; 2]> {
        let mut gaps = self.parted.clone();
        for joint in &self.joints {
            gaps.remove(&self.seats(joint));
        }
        gaps
    }

    /// How much blows have left of the joints, out of 255. For [`Self::wear`].
    /// It is less than nothing where only the weight on it holds a joint.
    pub fn worn(&self) -> impl Iterator<Item = ([u16; 2], i16)> + '_ {
        let left = |j: &Joint| (255. * j.left / (j.area * j.bond.toughness)).round() as i16;
        let all = self.joints.iter().map(move |j| (self.seats(j), left(j)));
        let tired = self.tired.iter().map(|(&of, &left)| (of, left));
        all.filter(|&(_, left)| left < 255).chain(tired)
    }

    /// Wear joints that are like new.
    pub fn wear(&mut self, worn: &BTreeMap<[u16; 2], i16>) {
        if self.waits() {
            self.tired = worn.clone();
            return;
        }
        for i in 0..self.joints.len() {
            if let Some(&left) = worn.get(&self.seats(&self.joints[i])) {
                self.joints[i].left *= f32::from(left) / 255.;
            }
        }
    }

    /// Part what stands from all that lost what it lay on. No weight has to be
    /// known for that.
    fn drop_hanging(&mut self) {
        let ground = self.pieces.len();
        // What each one holds up, one after the other, and where that begins.
        let pairs = |joint: &Joint| {
            let [a, b] = joint.of.map(|p| usize::from(p).min(ground));
            let up = |i: usize| joint.lies != Some(i);
            [(up(0), a, b), (up(1), b, a)]
        };
        let pairs = || self.joints.iter().flat_map(pairs).filter(|p| p.0);
        let mut from = vec![0; ground + 2];
        pairs().for_each(|(_, a, _)| from[a + 1] += 1);
        for i in 0..=ground {
            from[i + 1] += from[i];
        }
        let (mut holds, mut next) = (vec![0; from[ground + 1]], from.clone());
        for (_, a, b) in pairs() {
            holds[next[a]] = b;
            next[a] += 1;
        }
        let mut held = vec![false; ground + 1];
        let mut open = vec![ground];
        while let Some(piece) = open.pop() {
            if !std::mem::replace(&mut held[piece], true) {
                open.extend(&holds[from[piece]..from[piece + 1]]);
            }
        }
        for i in (0..self.joints.len()).rev() {
            let [a, b] = self.joints[i].of.map(|p| held[usize::from(p).min(ground)]);
            if a != b {
                self.part(i);
            }
        }
    }

    /// Take what no joint holds any more out of this cluster: each part that
    /// hangs together by itself. A cluster that `stands` keeps all that is
    /// joined to the ground, any other one its first part.
    pub fn shed(&mut self, stands: bool) -> Vec<Cluster> {
        if stands {
            self.drop_hanging();
        }
        let of = self.hang(stands);
        let kept = of[if stands { self.pieces.len() } else { 0 }];
        // Which part each is in, by the order that they come in.
        let mut numbers = BTreeMap::from([(kept, 0)]);
        let of: Vec<_> = of[..self.pieces.len()]
            .iter()
            .map(|root| {
                let next = numbers.len();
                *numbers.entry(*root).or_insert(next)
            })
            .collect();
        if numbers.len() == 1 {
            return Vec::new();
        }
        let parts = self.split(&of, 1);
        // What only lay on each other falls apart, like the drums of a column or a
        // cup and its table, and plaster comes off its laths.
        let falls = [&material::DRY, &material::LAID, &material::KEYS];
        let mut apart = Vec::new();
        for mut part in parts {
            part.joints.retain(|j| !falls.contains(&j.bond));
            apart.extend(part.shed(false));
            apart.push(part);
        }
        apart
    }

    /// The first of those that each piece hangs together with, and the ground does, or
    /// not through that.
    fn hang(&self, ground: bool) -> Vec<usize> {
        let n = self.pieces.len();
        let mut root: Vec<usize> = (0..=n).collect();
        for joint in self.joints.iter().filter(|j| ground || j.of[1] != GROUND) {
            let [a, b] = joint.of.map(|p| find(&mut root, usize::from(p).min(n)));
            root[a.max(b)] = a.min(b);
        }
        (0..=n).map(|i| find(&mut root, i)).collect()
    }

    /// Keep what is in part 0 and take out the others. No joint is between two of them, and
    /// so many of them stand on the ground.
    fn split(&mut self, of: &[usize], stand: usize) -> Vec<Self> {
        let count = of.iter().max().map_or(0, |last| last + 1).max(1);
        let mut parts = vec![Self::default(); count];
        parts[0].shaken = std::mem::take(&mut self.shaken);
        // Where each went, by its place and by its seat.
        let mut place = Vec::with_capacity(of.len());
        let mut seats = Vec::with_capacity(of.len());
        for (piece, &part) in self.pieces.iter().zip(of) {
            place.push(parts[part].pieces.len() as u16);
            parts[part].pieces.push(*piece);
            seats.push((piece.seat, part));
        }
        for joint in &self.joints {
            let to = joint.of.map(|p| place.get(usize::from(p)));
            parts[of[usize::from(joint.of[0])]].joints.push(Joint {
                of: to.map(|p| *p.unwrap_or(&GROUND)),
                ..*joint
            });
        }
        // A gap belongs to each part that has a piece on both sides of it.
        seats.sort_unstable();
        seats.dedup();
        for [a, b] in std::mem::take(&mut self.parted) {
            let first = seats.partition_point(|s| s.0 < a);
            for &(_, part) in seats[first..].iter().take_while(|s| s.0 == a) {
                let there = b == GROUND && part < stand;
                if there || seats.binary_search(&(b, part)).is_ok() {
                    parts[part].parted.insert([a, b]);
                }
            }
        }
        *self = parts.remove(0);
        parts
    }

    /// Take out all that hangs together with some of its pieces, but not what only stands
    /// on the same ground.
    pub(super) fn take(&mut self, begins: impl Fn(&Piece) -> bool) -> Self {
        let of = self.hang(false);
        let roots: BTreeSet<_> = (self.pieces.iter().zip(&of))
            .filter_map(|(piece, root)| begins(piece).then_some(*root))
            .collect();
        let of: Vec<_> = of[..self.pieces.len()]
            .iter()
            .map(|root| usize::from(roots.contains(root)))
            .collect();
        // A gap to something that stays is not forgotten.
        let gaps = self.parted.clone();
        let out = self.split(&of, 2).pop().unwrap_or_default();
        self.parted = gaps;
        out
    }

    /// Lose some of its pieces, and the joints to them.
    pub(super) fn drop(&mut self, goes: impl Fn(&Piece) -> bool) {
        let of: Vec<_> = (self.pieces.iter())
            .map(|piece| usize::from(goes(piece)))
            .collect();
        let gone = |p: &u16| of.get(usize::from(*p)) == Some(&1);
        self.joints.retain(|joint| !joint.of.iter().any(gone));
        self.split(&of, 1);
    }

    /// Put something back that was taken out, in the order of the seats.
    pub(super) fn put(&mut self, other: Self) {
        let had = self.pieces.len();
        self.pieces.extend(other.pieces);
        let mut order: Vec<_> = (0..self.pieces.len()).collect();
        order.sort_by_key(|&i| self.pieces[i]);
        let mut place = vec![0; order.len()];
        for (to, &from) in order.iter().enumerate() {
            place[from] = to as u16;
        }
        self.pieces = order.into_iter().map(|i| self.pieces[i]).collect();
        let joints = std::mem::take(&mut self.joints).into_iter();
        let all = joints
            .map(|j| (0, j))
            .chain(other.joints.into_iter().map(|j| (had, j)));
        self.joints = all
            .map(|(first, joint)| Joint {
                of: joint.of.map(|p| match p {
                    GROUND => GROUND,
                    p => place[first + usize::from(p)],
                }),
                ..joint
            })
            .collect();
        self.parted.extend(other.parted);
        self.shaken.extend(other.shaken);
    }

    pub fn mass(&self, plan: &Plan) -> f32 {
        self.pieces.iter().map(|p| p.mass(plan)).sum()
    }
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn union([a, b]: [V3; 2], [c, d]: [V3; 2]) -> [V3; 2] {
    let end = |f: fn(f32, f32) -> f32, p: V3, q: V3| std::array::from_fn(|k| f(p[k], q[k]));
    [end(f32::min, a, c), end(f32::max, b, d)]
}

pub fn cross([a, b, c]: V3, [x, y, z]: V3) -> V3 {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

/// Turn a vector by a unit quaternion, given as x, y, z, w.
pub fn turned([x, y, z, w]: [f32; 4], v: V3) -> V3 {
    let [a, b, c] = cross([x, y, z], v);
    let t = [2. * a, 2. * b, 2. * c];
    let [a, b, c] = cross([x, y, z], t);
    [
        v[0] + w * t[0] + a,
        v[1] + w * t[1] + b,
        v[2] + w * t[2] + c,
    ]
}

/// Pieces that lie somewhere else than they were built.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    /// Where their centre of mass is now.
    pub at: V3,
    /// How they are turned: a unit quaternion.
    pub turn: [f32; 4],
    pub pieces: Vec<Piece>,
}

/// What took pieces from where they were built to where their centre of mass
/// is `at` and they are turned.
pub fn moved(plan: &Plan, pieces: &[Piece], at: V3, turn: [f32; 4]) -> Frame {
    let off = turned(turn, center(plan, pieces));
    Frame {
        at: std::array::from_fn(|k| at[k] - off[k]),
        turn,
    }
}

impl Loose {
    /// Upright boxes that hold the pieces, as they lie now.
    pub fn boxes(&self, plan: &Plan) -> Vec<[V3; 2]> {
        let moved = moved(plan, &self.pieces, self.at, self.turn);
        let boxes = |piece: &Piece| piece.boxes(plan, &moved);
        self.pieces.iter().flat_map(boxes).collect()
    }
}

/// Centre of mass of pieces, as they were built.
pub fn center(plan: &Plan, pieces: &[Piece]) -> V3 {
    let (mut sum, mut mass) = ([0.; 3], 0.);
    for piece in pieces {
        let (m, c) = (piece.mass(plan), piece.center(plan));
        mass += m;
        for k in 0..3 {
            sum[k] += m * c[k];
        }
    }
    sum.map(|v| v / f32::max(mass, 1e-6))
}

/// 0 to 1, from a key.
fn roll(key: u32, k: u32) -> f32 {
    (variation(key ^ k.wrapping_mul(0x9e37_79b9)) >> 8) as f32 / 16_777_216.
}

#[cfg(test)]
mod breaks;
#[cfg(test)]
mod tests;
