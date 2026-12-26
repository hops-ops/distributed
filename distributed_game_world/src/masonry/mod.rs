//! Things built of pieces that break. A piece is made of voxels of one
//! material and sits in its seat on a lattice. A roof has a lattice of its own,
//! which is turned. Where two pieces touch, a joint of mortar or of pegs holds
//! them. A wall that stands and a part of it that falls are both a
//! [`Cluster`]: some pieces and the joints between them.
//!
//! Lengths are in metres, z is up, and strengths are in SI units.
use crate::variation;

pub mod cottage;
mod load;
mod strike;
pub mod wall;
pub mod wire;
pub use load::Load;
pub use strike::Blow;

pub type V3 = [f32; 3];

/// Edge of a voxel (m).
pub const CELL: f32 = 0.07;
/// The most voxels in a piece.
pub const MOST: usize = 256;
/// The partner in a joint with the ground.
pub const GROUND: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// Soft and quick to dress: most of a wall.
    Sandstone,
    /// Hard: corners, stones that bind a wall, and its coping.
    Granite,
    /// Timbers and boards. Its grain runs along the longest side.
    Oak,
}

impl Material {
    /// kg/m³
    pub const fn density(self) -> f32 {
        match self {
            Self::Sandstone => 2250.,
            Self::Granite => 2650.,
            Self::Oak => 720.,
        }
    }

    /// Work that opens a crack through it (J/m²), along the grain if it has
    /// one.
    pub const fn toughness(self) -> f32 {
        match self {
            Self::Sandstone => 110.,
            Self::Granite => 280.,
            Self::Oak => 110.,
        }
    }

    /// How much more a crack across the grain takes than one along it.
    pub const fn grain(self) -> f32 {
        match self {
            Self::Sandstone | Self::Granite => 1.,
            Self::Oak => 20.,
        }
    }
}

/// What holds two pieces together where they touch.
#[derive(Debug, PartialEq)]
pub struct Bond {
    /// Pull that parts it (Pa).
    pub tension: f32,
    /// Shear that it takes without any pressure (Pa).
    pub cohesion: f32,
    /// More shear per unit of pressure.
    pub friction: f32,
    /// Pressure that crushes it (Pa).
    pub crush: f32,
    /// Work that parts it (J/m²).
    pub toughness: f32,
}

/// Old lime mortar. It hardly holds against a pull.
pub static MORTAR: Bond = Bond {
    tension: 22e3,
    cohesion: 32e3,
    friction: 0.6,
    crush: 1.4e6,
    toughness: 26.,
};

/// Oak pegs through two timbers. They hold alike in every direction.
pub static PEGS: Bond = Bond {
    tension: 420e3,
    cohesion: 420e3,
    friction: 0.3,
    crush: 6e6,
    toughness: 900.,
};

/// Nails through a board.
pub static NAILS: Bond = Bond {
    tension: 60e3,
    cohesion: 110e3,
    friction: 0.3,
    crush: 6e6,
    toughness: 260.,
};

/// A timber let into stone, or a board nailed down on it.
pub static NOTCH: Bond = Bond {
    tension: 160e3,
    cohesion: 160e3,
    friction: 0.6,
    crush: 1.4e6,
    toughness: 120.,
};

impl Bond {
    fn between(a: &Seat, b: &Seat) -> &'static Self {
        match (a.material, b.material) {
            (Material::Oak, Material::Oak) if a.is_board() || b.is_board() => &NAILS,
            (Material::Oak, Material::Oak) => &PEGS,
            (Material::Oak, _) | (_, Material::Oak) => &NOTCH,
            _ => &MORTAR,
        }
    }
}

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
        let p = turned(self.turn, p);
        std::array::from_fn(|k| self.at[k] + p[k])
    }

    /// Where [`Frame::place`] took a point from.
    pub fn find(&self, p: V3) -> V3 {
        let [x, y, z, w] = self.turn;
        turned([-x, -y, -z, w], std::array::from_fn(|k| p[k] - self.at[k]))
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

/// Where a piece belongs, on a lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// Which of [`Plan::frames`].
    pub frame: u8,
    pub at: [i16; 3],
    pub size: [u8; 3],
    pub material: Material,
    /// The voxels of a whole piece. A stone can be cut to fit under a roof.
    pub cells: Cells,
}

impl Seat {
    /// A full block, on the first lattice.
    pub fn new(at: [i16; 3], size: [i16; 3], material: Material) -> Self {
        let size = size.map(|v| v as u8);
        let volume = size.iter().map(|&n| usize::from(n)).product();
        Self {
            frame: 0,
            at,
            size,
            material,
            cells: Cells::full(volume),
        }
    }

    pub fn volume(&self) -> usize {
        self.size.iter().map(|&n| usize::from(n)).product()
    }

    fn index(&self, [x, y, z]: [u8; 3]) -> usize {
        let [nx, ny, _] = self.size.map(usize::from);
        usize::from(x) + nx * (usize::from(y) + ny * usize::from(z))
    }

    /// The voxel of a lattice cell, if it lies in this seat.
    fn local(&self, cell: [i16; 3]) -> Option<usize> {
        let mut at = [0; 3];
        for k in 0..3 {
            let d = cell[k].wrapping_sub(self.at[k]);
            if d < 0 || d >= i16::from(self.size[k]) {
                return None;
            }
            at[k] = d as u8;
        }
        Some(self.index(at))
    }

    /// Voxel `i`, counted along x, then y, then z.
    pub fn voxel(&self, i: usize) -> [u8; 3] {
        let [nx, ny, _] = self.size.map(usize::from);
        [i % nx, i / nx % ny, i / (nx * ny)].map(|v| v as u8)
    }

    /// The lattice cell of a voxel.
    pub fn cell(&self, i: usize) -> [i16; 3] {
        let v = self.voxel(i);
        std::array::from_fn(|k| self.at[k] + i16::from(v[k]))
    }

    pub fn is_board(&self) -> bool {
        self.size.contains(&1)
    }

    /// Along which axis its grain runs.
    pub fn long(&self) -> usize {
        (0..3).max_by_key(|&k| self.size[k]).unwrap_or(0)
    }
}

/// A set of voxels of one seat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cells([u64; MOST / 64]);

impl Cells {
    pub fn full(n: usize) -> Self {
        Self(std::array::from_fn(|w| match n.saturating_sub(64 * w) {
            left @ 0..=63 => (1 << left) - 1,
            _ => u64::MAX,
        }))
    }

    pub fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }

    pub fn put(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    pub fn take(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }

    pub fn count(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn iter(self) -> impl Iterator<Item = usize> {
        (0..MOST).filter(move |&i| self.has(i))
    }
}

/// What is built, before anything happened to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The lattices. The ground lies below level 0 of the first one.
    pub frames: Vec<Frame>,
    pub seats: Vec<Seat>,
    /// The room between its walls, on the first lattice: from and to. Above it
    /// a roof rises by an eighth of a turn to the middle of its longer axis.
    pub inside: Option<[[i16; 3]; 2]>,
}

impl Plan {
    pub fn frame(&self, piece: &Piece) -> &Frame {
        &self.frames[usize::from(self.seats[usize::from(piece.seat)].frame)]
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
        let mut all = Cluster::default();
        for seat in 0..self.seats.len() as u16 {
            all.lay(self, self.whole(seat));
        }
        all
    }
}

/// A stone, or what is left of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub seat: u16,
    pub cells: Cells,
}

impl Piece {
    pub fn mass(&self, plan: &Plan) -> f32 {
        let seat = &plan.seats[usize::from(self.seat)];
        self.cells.count() as f32 * CELL.powi(3) * seat.material.density()
    }

    /// Its centre of mass, as it was built.
    pub fn center(&self, plan: &Plan) -> V3 {
        let seat = &plan.seats[usize::from(self.seat)];
        let mut sum = [0.; 3];
        for i in self.cells.iter() {
            let v = seat.voxel(i);
            for k in 0..3 {
                sum[k] += f32::from(v[k]) + 0.5;
            }
        }
        let k = CELL / self.cells.count().max(1) as f32;
        let at = corner(seat.at);
        plan.frame(self)
            .place(std::array::from_fn(|a| at[a] + sum[a] * k))
    }

    /// The box around its voxels, on its lattice (m).
    pub fn bounds(&self, plan: &Plan) -> [V3; 2] {
        bounds(&plan.seats[usize::from(self.seat)], self.cells.iter())
    }

    /// The boxes that it fills, on its lattice (m). A stone that was cut to fit
    /// has one for each of its layers.
    pub fn blocks(&self, plan: &Plan) -> Vec<[V3; 2]> {
        let seat = &plan.seats[usize::from(self.seat)];
        if seat.cells.count() == seat.volume() {
            return vec![self.bounds(plan)];
        }
        let layer = |z| self.cells.iter().filter(move |&i| seat.voxel(i)[2] == z);
        (0..seat.size[2])
            .filter(|&z| layer(z).next().is_some())
            .map(|z| bounds(seat, layer(z)))
            .collect()
    }

    /// Upright boxes that hold it after `moved` took it from where it was
    /// built. What lies askew is held by many short ones.
    pub fn boxes(&self, plan: &Plan, moved: &Frame) -> Vec<[V3; 2]> {
        let frame = plan.frame(self).on(moved);
        // Whether each side still runs along one of the room's.
        let level: [bool; 3] = std::array::from_fn(|k| {
            let mut side = [0.; 3];
            side[k] = 1.;
            turned(frame.turn, side).iter().any(|v| v.abs() > 0.999)
        });
        let mut out = Vec::new();
        for [lo, hi] in self.blocks(plan) {
            let count: [usize; 3] = std::array::from_fn(|k| {
                if level[k] {
                    1
                } else {
                    ((hi[k] - lo[k]) / SHORT).ceil().max(1.) as usize
                }
            });
            for i in 0..count.iter().product() {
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
                out.push([lo.map(|v| v - HAIR), hi.map(|v| v + HAIR)]);
            }
        }
        out
    }
}

/// Boxes overlap this far (m), so that nothing slips between two of them.
const HAIR: f32 = 5e-5;
/// The longest box that may lie askew (m).
const SHORT: f32 = 4.5 * CELL;

/// The lower corner of a cell, on its lattice (m).
pub fn corner(cell: [i16; 3]) -> V3 {
    cell.map(|v| f32::from(v) * CELL)
}

fn bounds(seat: &Seat, cells: impl Iterator<Item = usize>) -> [V3; 2] {
    let (mut lo, mut hi) = ([u8::MAX; 3], [0; 3]);
    for i in cells {
        let v = seat.voxel(i);
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k] + 1);
        }
    }
    [lo, hi].map(|v| corner(std::array::from_fn(|k| seat.at[k] + i16::from(v[k]))))
}

/// What is between two pieces that touch, or below one on the ground.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    /// Places in [`Cluster::pieces`]. The second one may be [`GROUND`].
    pub of: [u16; 2],
    pub bond: &'static Bond,
    /// The axis that it lies across, or the closest one.
    pub axis: usize,
    /// Middle of the contact, as it was built.
    pub center: V3,
    /// m²
    pub area: f32,
    /// Second moment of the area about each axis (m⁴). The one about its own
    /// axis is the polar one.
    moment: V3,
    /// Reach of the contact from its middle along each axis (m).
    reach: V3,
    /// Work that it still takes to part it (J).
    pub left: f32,
}

/// Pieces held together, and what has parted between them.
#[derive(Clone, Debug, Default)]
pub struct Cluster {
    pub pieces: Vec<Piece>,
    pub joints: Vec<Joint>,
    /// Pairs of seats between which the mortar is gone.
    pub parted: Vec<[u16; 2]>,
}

fn pair(a: u16, b: u16) -> [u16; 2] {
    [a.min(b), a.max(b)]
}

impl Cluster {
    /// Put a piece into its seat and join it to everything there that it
    /// touches, but where the mortar is gone already.
    pub fn lay(&mut self, plan: &Plan, piece: Piece) {
        let me = self.pieces.len() as u16;
        let seat = &plan.seats[usize::from(piece.seat)];
        for (other, with) in self.pieces.iter().enumerate() {
            let gap = &plan.seats[usize::from(with.seat)];
            // Parts of one stone have a crack between them.
            if with.seat == piece.seat
                || !near(plan, seat, gap)
                || self.parted.contains(&pair(piece.seat, with.seat))
            {
                continue;
            }
            let joint = if seat.frame == gap.frame {
                contact(plan, &piece, |cell| {
                    gap.local(cell).is_some_and(|i| with.cells.has(i))
                })
            } else {
                // Always from the same side, so that it is the same joint
                // whichever of the two was laid first.
                let (from, to) = if seat.frame > gap.frame {
                    (&piece, with)
                } else {
                    (with, &piece)
                };
                let (own, its) = (plan.frame(from), plan.frame(to));
                let there = &plan.seats[usize::from(to.seat)];
                contact(plan, from, |cell| {
                    let middle = corner(cell).map(|v| v + 0.5 * CELL);
                    let on = its.find(own.place(middle));
                    let cell = on.map(|v| (v / CELL).floor() as i16);
                    there.local(cell).is_some_and(|i| to.cells.has(i))
                })
            };
            // Nothing holds two timbers that lie side by side.
            let loose = |joint: &Joint| {
                let [a, b] = [seat, gap].map(|s| plan.along(s, s.long()));
                let same = (0..3).map(|k| a[k] * b[k]).sum::<f32>().abs() > 0.9;
                let oak = [seat, gap].iter().all(|s| s.material == Material::Oak);
                oak && same && a[joint.axis].abs() < 0.7
            };
            self.joints.extend(
                joint
                    .filter(|joint| !loose(joint))
                    .map(|joint| joint.with([me, other as u16], Bond::between(seat, gap))),
            );
        }
        if seat.frame == 0 && seat.at[2] <= 0 && !self.parted.contains(&pair(piece.seat, GROUND)) {
            let joint = contact(plan, &piece, |cell| cell[2] < 0);
            self.joints
                .extend(joint.map(|joint| joint.with([me, GROUND], &MORTAR)));
        }
        self.pieces.push(piece);
    }

    /// Remember that a joint is gone.
    fn part(&mut self, joint: usize) {
        let [a, b] = self.joints.swap_remove(joint).of;
        let seat = |p: u16| self.pieces.get(usize::from(p)).map_or(GROUND, |p| p.seat);
        let gone = pair(seat(a), seat(b));
        if !self.parted.contains(&gone) {
            self.parted.push(gone);
        }
    }

    /// Take what no joint holds any more out of this cluster: each part that
    /// hangs together by itself. A cluster that `stands` keeps all that is
    /// joined to the ground, any other one its first part.
    pub fn shed(&mut self, stands: bool) -> Vec<Cluster> {
        let n = self.pieces.len();
        // The lowest place that each piece is joined to.
        let mut root: Vec<usize> = (0..=n).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        for joint in &self.joints {
            let [a, b] = joint.of.map(|p| find(&mut root, usize::from(p).min(n)));
            root[a.max(b)] = a.min(b);
        }
        let kept = find(&mut root, if stands { n } else { 0 });
        let of: Vec<usize> = (0..n).map(|i| find(&mut root, i)).collect();
        if of.iter().all(|&r| r == kept) {
            return Vec::new();
        }
        let mut parts: Vec<(usize, Cluster)> = vec![(kept, Cluster::default())];
        let mut place = Vec::with_capacity(n);
        for (i, piece) in self.pieces.iter().enumerate() {
            let part = parts.iter().position(|p| p.0 == of[i]).unwrap_or_else(|| {
                parts.push((of[i], Cluster::default()));
                parts.len() - 1
            });
            place.push((part, parts[part].1.pieces.len() as u16));
            parts[part].1.pieces.push(*piece);
        }
        for joint in &self.joints {
            let (part, a) = place[usize::from(joint.of[0])];
            let b = place.get(usize::from(joint.of[1])).map_or(GROUND, |p| p.1);
            parts[part].1.joints.push(Joint {
                of: [a, b],
                ..*joint
            });
        }
        let mut parts = parts.into_iter().map(|p| p.1);
        let mut parted = std::mem::take(&mut self.parted);
        *self = parts.next().expect("the part that is kept");
        let mut shed: Vec<_> = parts.collect();
        // A gap belongs to the part that has a piece on both sides of it.
        for part in &mut shed {
            let has = |s: u16| part.pieces.iter().any(|p| p.seat == s);
            part.parted = parted
                .iter()
                .copied()
                .filter(|p| p.iter().all(|&s| has(s)))
                .collect();
        }
        let has = |s: u16| s == GROUND || self.pieces.iter().any(|p| p.seat == s);
        parted.retain(|p| p.iter().all(|&s| has(s)));
        self.parted = parted;
        shed
    }

    pub fn mass(&self, plan: &Plan) -> f32 {
        self.pieces.iter().map(|p| p.mass(plan)).sum()
    }
}

/// Whether two seats may touch.
fn near(plan: &Plan, a: &Seat, b: &Seat) -> bool {
    if a.frame == b.frame {
        return (0..3).all(|k| {
            a.at[k] <= b.at[k] + i16::from(b.size[k]) && b.at[k] <= a.at[k] + i16::from(a.size[k])
        });
    }
    let half = |s: &Seat| s.size.map(|v| 0.5 * f32::from(v) * CELL);
    let middle = |s: &Seat| {
        let (at, half) = (corner(s.at), half(s));
        plan.frames[usize::from(s.frame)].place(std::array::from_fn(|k| at[k] + half[k]))
    };
    let (p, q) = (middle(a), middle(b));
    let apart: V3 = std::array::from_fn(|k| q[k] - p[k]);
    let far = |v: V3| v.iter().map(|v| v * v).sum::<f32>().sqrt();
    if far(apart) > far(half(a)) + far(half(b)) + CELL {
        return false;
    }
    // Along each side of one, whether the other one comes that close.
    let sides = |s: &Seat| -> [V3; 3] { std::array::from_fn(|k| plan.along(s, k)) };
    let dot = |a: V3, b: V3| (0..3).map(|k| a[k] * b[k]).sum::<f32>();
    let ([m, n], [g, h]) = ([sides(a), sides(b)], [half(a), half(b)]);
    let reach = |way: V3| -> f32 {
        (0..3)
            .map(|k| g[k] * dot(m[k], way).abs() + h[k] * dot(n[k], way).abs())
            .sum()
    };
    let mut ways = m.iter().chain(&n);
    ways.all(|&way| dot(apart, way).abs() < reach(way) + CELL)
}

impl Joint {
    fn with(self, of: [u16; 2], bond: &'static Bond) -> Self {
        Self {
            of,
            bond,
            left: self.area * bond.toughness,
            ..self
        }
    }
}

/// The faces of a piece behind which `there` finds something, on the side
/// where most of them are.
fn contact(plan: &Plan, piece: &Piece, there: impl Fn([i16; 3]) -> bool) -> Option<Joint> {
    let seat = &plan.seats[usize::from(piece.seat)];
    let frame = plan.frame(piece);
    let mut faces: [Vec<V3>; 3] = Default::default();
    for i in piece.cells.iter() {
        let cell = seat.cell(i);
        for (axis, faces) in faces.iter_mut().enumerate() {
            for side in [-1, 1] {
                let mut next = cell;
                next[axis] += side;
                let own = seat.local(next).is_some_and(|i| piece.cells.has(i));
                if !own && there(next) {
                    let mut p = corner(cell).map(|v| v + 0.5 * CELL);
                    p[axis] += f32::from(side) * 0.5 * CELL;
                    faces.push(frame.place(p));
                }
            }
        }
    }
    let most = (0..3).max_by_key(|&k| faces[k].len())?;
    let faces = &faces[most];
    let n = faces.len() as f32;
    if faces.is_empty() {
        return None;
    }
    let mut normal = [0.; 3];
    normal[most] = 1.;
    let normal = turned(frame.turn, normal);
    let axis = (0..3).max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))?;
    let center: V3 = std::array::from_fn(|k| faces.iter().map(|p| p[k]).sum::<f32>() / n);
    let face = CELL * CELL;
    // Spread of the contact along each axis, then turned into moments.
    let mut spread = [0.; 3];
    let mut reach = [0.; 3];
    let flat = normal[axis].abs() > 0.999;
    for k in (0..3).filter(|&k| k != axis || !flat) {
        for p in faces {
            let d = p[k] - center[k];
            spread[k] += face * (d * d + face / 12.);
            reach[k] = f32::max(reach[k], d.abs() + 0.5 * CELL);
        }
    }
    Some(Joint {
        of: [0, 0],
        bond: &MORTAR,
        axis,
        center,
        area: n * face,
        moment: std::array::from_fn(|k| spread[(k + 1) % 3] + spread[(k + 2) % 3]),
        reach,
        left: 0.,
    })
}

/// Turn a vector by a unit quaternion, given as x, y, z, w.
pub fn turned(q: [f32; 4], v: V3) -> V3 {
    let cross = |a: V3, b: V3| -> V3 {
        std::array::from_fn(|k| {
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            a[i] * b[j] - a[j] * b[i]
        })
    };
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|v| 2. * v);
    let w = cross(u, t);
    std::array::from_fn(|k| v[k] + q[3] * t[k] + w[k])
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
mod tests;
