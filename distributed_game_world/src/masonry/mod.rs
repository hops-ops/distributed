//! Things built of pieces that break. A piece is made of voxels of one
//! material and sits in its seat on a lattice. Where two pieces touch, a joint
//! of mortar holds them. A wall that stands and a part of it that falls are
//! both a [`Cluster`]: some pieces and the joints between them.
//!
//! Lengths are in metres, z is up, and strengths are in SI units.
use crate::variation;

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
}

impl Material {
    /// kg/m³
    pub const fn density(self) -> f32 {
        match self {
            Self::Sandstone => 2250.,
            Self::Granite => 2650.,
        }
    }

    /// Work that opens a crack through it (J/m²).
    pub const fn toughness(self) -> f32 {
        match self {
            Self::Sandstone => 110.,
            Self::Granite => 280.,
        }
    }
}

/// What fills the joints: old lime mortar.
pub struct Mortar;
impl Mortar {
    /// Pull that parts it (Pa).
    pub const TENSION: f32 = 22e3;
    /// Shear that it takes without any pressure (Pa).
    pub const COHESION: f32 = 32e3;
    /// More shear per unit of pressure.
    pub const FRICTION: f32 = 0.6;
    /// Pressure that crushes it (Pa).
    pub const CRUSH: f32 = 1.4e6;
    /// Work that parts it (J/m²).
    pub const TOUGHNESS: f32 = 26.;
}

/// Where a piece belongs, on the lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub at: [i16; 3],
    pub size: [u8; 3],
    pub material: Material,
}

impl Seat {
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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Height of the lattice's level 0 (m).
    pub floor: f32,
    pub seats: Vec<Seat>,
}

impl Plan {
    /// The lower corner of a lattice cell.
    pub fn corner(&self, cell: [i16; 3]) -> V3 {
        let [x, y, z] = cell.map(|v| f32::from(v) * CELL);
        [x, y, z + self.floor]
    }

    pub fn whole(&self, seat: u16) -> Piece {
        Piece {
            seat,
            cells: Cells::full(self.seats[usize::from(seat)].volume()),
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
        let [x, y, z] = plan.corner(seat.at);
        let k = CELL / self.cells.count().max(1) as f32;
        [x + sum[0] * k, y + sum[1] * k, z + sum[2] * k]
    }

    /// The box around its voxels, as it was built.
    pub fn bounds(&self, plan: &Plan) -> [V3; 2] {
        let seat = &plan.seats[usize::from(self.seat)];
        let (mut lo, mut hi) = ([u8::MAX; 3], [0; 3]);
        for i in self.cells.iter() {
            let v = seat.voxel(i);
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k] + 1);
            }
        }
        [lo, hi].map(|v| plan.corner(std::array::from_fn(|k| seat.at[k] + i16::from(v[k]))))
    }
}

/// The mortar between two pieces that touch, or below one on the ground.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    /// Places in [`Cluster::pieces`]. The second one may be [`GROUND`].
    pub of: [u16; 2],
    /// The axis that it lies across.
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
            let near = (0..3).all(|k| {
                seat.at[k] <= gap.at[k] + i16::from(gap.size[k])
                    && gap.at[k] <= seat.at[k] + i16::from(seat.size[k])
            });
            // Parts of one stone have a crack between them.
            if near
                && with.seat != piece.seat
                && !self.parted.contains(&pair(piece.seat, with.seat))
            {
                let joint = contact(plan, &piece, |cell| {
                    gap.local(cell).is_some_and(|i| with.cells.has(i))
                });
                self.joints.extend(joint.map(|joint| Joint {
                    of: [me, other as u16],
                    ..joint
                }));
            }
        }
        if seat.at[2] <= 0 && !self.parted.contains(&pair(piece.seat, GROUND)) {
            let joint = contact(plan, &piece, |cell| cell[2] < 0);
            self.joints.extend(joint.map(|joint| Joint {
                of: [me, GROUND],
                ..joint
            }));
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

/// The faces of a piece behind which `there` finds something, on the side
/// where most of them are.
fn contact(plan: &Plan, piece: &Piece, there: impl Fn([i16; 3]) -> bool) -> Option<Joint> {
    let seat = &plan.seats[usize::from(piece.seat)];
    let mut faces: [Vec<V3>; 3] = Default::default();
    for i in piece.cells.iter() {
        let v = seat.voxel(i);
        let cell: [i16; 3] = std::array::from_fn(|k| seat.at[k] + i16::from(v[k]));
        for (axis, faces) in faces.iter_mut().enumerate() {
            for side in [-1, 1] {
                let mut next = cell;
                next[axis] += side;
                if there(next) {
                    let mut p = plan.corner(cell).map(|v| v + 0.5 * CELL);
                    p[axis] += f32::from(side) * 0.5 * CELL;
                    faces.push(p);
                }
            }
        }
    }
    let axis = (0..3).max_by_key(|&k| faces[k].len())?;
    let faces = &faces[axis];
    let n = faces.len() as f32;
    if faces.is_empty() {
        return None;
    }
    let center: V3 = std::array::from_fn(|k| faces.iter().map(|p| p[k]).sum::<f32>() / n);
    let face = CELL * CELL;
    // Spread of the contact along each axis, then turned into moments.
    let mut spread = [0.; 3];
    let mut reach = [0.; 3];
    for k in (0..3).filter(|&k| k != axis) {
        for p in faces {
            let d = p[k] - center[k];
            spread[k] += face * (d * d + face / 12.);
            reach[k] = f32::max(reach[k], d.abs() + 0.5 * CELL);
        }
    }
    let area = n * face;
    Some(Joint {
        of: [0, 0],
        axis,
        center,
        area,
        moment: std::array::from_fn(|k| spread[(k + 1) % 3] + spread[(k + 2) % 3]),
        reach,
        left: area * Mortar::TOUGHNESS,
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

impl Loose {
    /// The upright box around each piece, as it lies now.
    pub fn boxes(&self, plan: &Plan) -> Vec<[V3; 2]> {
        let center = center(plan, &self.pieces);
        self.pieces
            .iter()
            .map(|piece| {
                let [lo, hi] = piece.bounds(plan);
                let middle = turned(
                    self.turn,
                    std::array::from_fn(|k| 0.5 * (lo[k] + hi[k]) - center[k]),
                );
                let mut half = [0.; 3];
                for k in 0..3 {
                    let mut edge = [0.; 3];
                    edge[k] = 0.5 * (hi[k] - lo[k]);
                    let edge = turned(self.turn, edge);
                    for (half, edge) in half.iter_mut().zip(edge) {
                        *half += edge.abs();
                    }
                }
                [-1., 1.].map(|s| std::array::from_fn(|k| self.at[k] + middle[k] + s * half[k]))
            })
            .collect()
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
