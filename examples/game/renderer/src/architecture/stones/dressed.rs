//! Pieces with straight sides or turned ones: what was sawn, cast, cut or
//! pressed. A whole one is just its sides, and joints and edges are up to the
//! shader. Where something broke off, the voxels below show: their corners are
//! pulled to where matter is left, so that no cube is seen.
use super::{cell_key, unit, Skin};
use distributed_game_world::masonry::{turned, Form, Frame, Material, Piece, Plan, Seat, V3};
use game_sim::grid::hash32;
use std::collections::HashMap;

/// No edge of a face is near (m).
const FAR: f32 = 50.;
/// How far the corners of a break are pulled in, and how far they stray, in
/// voxels.
const PULL: f32 = 0.45;
const STRAY: f32 = 0.26;
/// Sides of a round piece, for each side of its box.
const SIDES: u8 = 8;
/// Half of the angle that a flat part of a bent face spans at most.
const BEND: f32 = 0.055;

/// What a corner of a piece looks like, for `Skin`.
struct Dress<'a> {
    seat: &'a Seat,
    frame: &'a Frame,
    /// Axes of the lattice, the longest one of the piece first.
    order: [usize; 3],
    middle: V3,
    /// Kind and paint, in `Skin::uv1`.
    code: f32,
    tone: f32,
}

impl<'a> Dress<'a> {
    fn of(plan: &'a Plan, piece: &Piece) -> Self {
        let seat = piece.seat(plan);
        let mut order = [0, 1, 2];
        order.sort_by_key(|&k| -seat.size[k]);
        let half = seat.grid.map(|n| 0.5 * f32::from(n));
        Self {
            seat,
            frame: plan.frame(piece),
            order,
            middle: seat.point(half),
            code: f32::from(seat.material as u8) + 32. * f32::from(seat.paint),
            tone: unit(hash32(u32::from(piece.seat) ^ 0x51ed_270b)),
        }
    }

    /// Half of what a face across `axis` measures at a height, in the order of
    /// its other two axes. Something round has no edge around it.
    fn half(&self, axis: usize, voxels: V3) -> [f32; 2] {
        let size = self.seat.size.map(|v| 0.5e-3 * f32::from(v));
        let half = |k: usize| match self.seat.form {
            Form::Round { .. } if k < 2 => FAR,
            // The edges of its beds are bent.
            Form::Arc { .. } if k == 2 => FAR,
            Form::Arc { inner, .. } if k == 0 => {
                let up = voxels[2] / f32::from(self.seat.grid[2]);
                size[0] * (inner + (1. - inner) * up)
            }
            Form::Wedge(foot) if k == 0 => {
                let up = voxels[2] / f32::from(self.seat.grid[2]);
                size[0] * (foot + (1. - foot) * up)
            }
            _ => size[k],
        };
        let mut others = self.order.into_iter().filter(|&k| k != axis);
        std::array::from_fn(|_| others.next().map_or(FAR, half))
    }

    /// Put a corner into a skin, on a face across `axis` of its box or on a
    /// break. Its number.
    fn corner(
        &self,
        skin: &mut Skin,
        inside: bool,
        axis: Option<usize>,
        at: V3,
        fresh: f32,
    ) -> u32 {
        let number = skin.positions.len() as u32 / 3;
        let p = self.seat.point(at);
        let [x, y, z] = self.frame.place(p);
        let [a, b, c] = self.order.map(|k| p[k] - self.middle[k]);
        let half = axis.map_or([FAR; 2], |k| self.half(k, at));
        // Which axis of the piece the face is across, from 1 on.
        let face = axis.and_then(|k| self.order.iter().position(|&o| o == k));
        let face = face.map_or(4., |k| k as f32 + 1.);
        skin.positions.extend([x, z, y]);
        skin.uv.extend([a, b]);
        skin.uv1.extend([c, self.code + 8192. * face]);
        skin.uv2.extend(half);
        let up = if inside { -1. } else { 0. };
        skin.colors.extend([self.tone, z, up, fresh]);
        number
    }
}

/// Whether the middle of a face is in one of the halls, just out of it.
fn within(plan: &Plan, piece: &Piece, at: V3, out: V3) -> bool {
    let frame = plan.frame(piece);
    let out = turned(frame.turn, out);
    let p = frame.place(at);
    let p = plan.frames[0].find(std::array::from_fn(|k| p[k] + 0.03 * out[k]));
    plan.halls.iter().any(|hall| {
        let [from, to] = [hall.from, hall.to].map(|v| v.map(|v| f32::from(v) * 1e-3));
        let wide = (0..2).all(|k| (from[k]..to[k]).contains(&p[k]));
        let rise = hall.pitch * 0.5 * (to[0] - from[0]).min(to[1] - from[1]);
        wide && (from[2] - 0.1..to[2] + rise).contains(&p[2])
    })
}

fn cross(u: V3, v: V3) -> V3 {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn norm(v: V3) -> V3 {
    let far = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    v.map(|v| v / far)
}

/// Which way a side of a seat looks at a point on it, on its lattice.
fn outward(seat: &Seat, axis: usize, side: u8, at: V3) -> V3 {
    let sign = 2. * f32::from(side) - 1.;
    if seat.form == Form::Block {
        let mut out = [0.; 3];
        out[axis] = sign;
        return out;
    }
    let along = |k: usize| -> V3 {
        let most = f32::from(seat.grid[k]);
        let step = |by: f32| {
            let mut p = at;
            p[k] = (p[k] + by * most).clamp(0., most);
            seat.point(p)
        };
        let (p, q) = (step(-0.01), step(0.01));
        std::array::from_fn(|i| q[i] - p[i])
    };
    let out = cross(along((axis + 1) % 3), along((axis + 2) % 3));
    norm(out.map(|v| sign * v))
}

impl Skin {
    /// A piece, or what is left of it, without the sides of its box that
    /// something `buries`.
    pub(super) fn dress(&mut self, plan: &Plan, piece: &Piece, buries: impl Fn(usize, u8) -> bool) {
        let dress = Dress::of(plan, piece);
        if piece.cells.count() == dress.seat.volume() {
            for (axis, side) in (0..3).flat_map(|k| [(k, 0), (k, 1)]) {
                if !buries(axis, side) {
                    self.side(plan, piece, &dress, axis, side);
                }
            }
        } else {
            self.broken(plan, piece, &dress, buries);
        }
    }

    /// One side of a whole piece.
    fn side(&mut self, plan: &Plan, piece: &Piece, dress: &Dress, axis: usize, side: u8) {
        let seat = dress.seat;
        let lines = |k: usize| -> Vec<f32> {
            let all = f32::from(seat.grid[k]);
            match seat.form {
                Form::Round { .. } if k < 2 => (0..=SIDES)
                    .map(|i| all * f32::from(i) / f32::from(SIDES))
                    .collect(),
                Form::Round { profile, .. } => profile.iter().map(|p| all * p[0]).collect(),
                Form::Arc { half, .. } if k == 0 => {
                    let parts = (half / BEND).ceil().max(1.);
                    (0..=parts as u8)
                        .map(|i| all * f32::from(i) / parts)
                        .collect()
                }
                _ => vec![0., all],
            }
        };
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let (across, along) = (lines(a), lines(b));
        let at = |i: f32, j: f32| {
            let mut at = [0.; 3];
            at[axis] = f32::from(side) * f32::from(seat.grid[axis]);
            (at[a], at[b]) = (i, j);
            at
        };
        let middle = at(0.5 * f32::from(seat.grid[a]), 0.5 * f32::from(seat.grid[b]));
        let out = outward(seat, axis, side, middle);
        let inside = within(plan, piece, seat.point(middle), out);
        let first = self.positions.len() as u32 / 3;
        for &j in &along {
            for &i in &across {
                let at = at(i, j);
                let number = dress.corner(self, inside, Some(axis), at, 0.) as usize;
                let out = outward(seat, axis, side, at);
                let [x, y, up] = turned(dress.frame.turn, out);
                self.normals.extend([x, up, y]);
                if !inside {
                    self.colors[4 * number + 2] = up.max(0.);
                }
            }
        }
        let row = across.len() as u32;
        for j in 1..along.len() as u32 {
            for i in 1..row {
                let q = first + j * row + i;
                self.face([q - row - 1, q - row, q, q - 1], side == 1);
            }
        }
    }

    /// What is left of a piece: its sides as they were, but with a ragged edge,
    /// and the break behind them.
    fn broken(
        &mut self,
        plan: &Plan,
        piece: &Piece,
        dress: &Dress,
        buries: impl Fn(usize, u8) -> bool,
    ) {
        let seat = dress.seat;
        let grid = seat.grid.map(i32::from);
        let there = |cells: &distributed_game_world::masonry::Cells, c: [i32; 3]| {
            let within = (0..3).all(|k| (0..grid[k]).contains(&c[k]));
            within && cells.has((c[0] + grid[0] * (c[1] + grid[1] * c[2])) as usize)
        };
        let left = |c| there(&piece.cells, c);
        let lost = |c| there(&seat.cells, c) && !left(c);
        // Around a corner: how many voxels are gone, and where the others are.
        let around = |corner: [i32; 3]| {
            let (mut gone, mut sum, mut count) = (0, [0.; 3], 0.);
            for i in 0..8 {
                let side: [i32; 3] = std::array::from_fn(|k| (i >> k & 1) - 1);
                let cell = std::array::from_fn(|k| corner[k] + side[k]);
                gone += i32::from(lost(cell));
                if left(cell) {
                    count += 1.;
                    for (sum, side) in sum.iter_mut().zip(side) {
                        *sum += side as f32 + 0.5;
                    }
                }
            }
            (gone, sum.map(|v| v / f32::max(count, 1.)))
        };
        let key = hash32(u32::from(piece.seat));
        let place = |corner: [i32; 3], gone: i32, toward: V3| -> V3 {
            std::array::from_fn(|k| {
                let at = corner[k] as f32;
                // What was a side of the piece still is one.
                if gone == 0 || corner[k] == 0 || corner[k] == grid[k] {
                    return at;
                }
                let stray = 2. * unit(cell_key(corner, 11 + k as u32) ^ key) - 1.;
                let long = seat.material.is_wood() && k == dress.order[0];
                at + PULL * toward[k] + stray * if long { 0.46 } else { STRAY }
            })
        };
        let mut corners = HashMap::new();
        let (first, from) = (self.positions.len() / 3, self.indices.len());
        let round = matches!(seat.form, Form::Round { .. });
        for i in piece.cells.iter() {
            let cell = seat.voxel(i).map(i32::from);
            for (axis, side) in (0..3).flat_map(|k| [(k, 0_u8), (k, 1)]) {
                let mut next = cell;
                next[axis] += 2 * i32::from(side) - 1;
                let rim = !(0..grid[axis]).contains(&next[axis]);
                if left(next) || rim && buries(axis, side) {
                    continue;
                }
                let torn = lost(next);
                // Corners belong to one side, or all of the break to each other.
                let sheet = match (torn, round && axis < 2) {
                    (true, _) => 6,
                    (false, true) => 0,
                    _ => 2 * axis + usize::from(side),
                };
                let mut out = [0.; 3];
                out[axis] = 2. * f32::from(side) - 1.;
                let inside = within(plan, piece, seat.middle(i), out.map(|v| 3. * v));
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let numbers = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[i, j]| {
                    let mut c = cell;
                    c[axis] += i32::from(side);
                    c[a] += i;
                    c[b] += j;
                    *corners.entry((c, sheet)).or_insert_with(|| {
                        let (gone, toward) = around(c);
                        let fresh = match (torn, gone) {
                            (true, _) => 1.,
                            (_, 0) => 0.,
                            _ => 0.4,
                        };
                        let axis = (!torn).then_some(axis);
                        dress.corner(self, inside, axis, place(c, gone, toward), fresh)
                    })
                });
                self.face(numbers, side == 1);
            }
        }
        self.smooth(first, from);
    }
}

/// For each side of a whole block whether others that are whole hide all of it.
pub(super) fn buried(
    plan: &Plan,
    seat: &Seat,
    near: &[u16],
    whole: &[bool],
    axis: usize,
    side: u8,
) -> bool {
    if seat.form != Form::Block {
        return false;
    }
    let ends = seat.ends().map(|p| p.map(i32::from));
    let plane = ends[usize::from(side)][axis];
    let others = [(axis + 1) % 3, (axis + 2) % 3];
    let covers = |&other: &u16| -> i64 {
        let it = &plan.seats[usize::from(other)];
        let hides = it.frame == seat.frame
            && it.form == Form::Block
            && it.material != Material::Glass
            && it.cells.count() == it.volume()
            && whole[usize::from(other)];
        let [lo, hi] = it.ends().map(|p| p.map(i32::from));
        if !hides || ([hi, lo][usize::from(side)][axis] - plane).abs() > 1 {
            return 0;
        }
        let shared = others.map(|k| (hi[k].min(ends[1][k]) - lo[k].max(ends[0][k])).max(0));
        i64::from(shared[0]) * i64::from(shared[1])
    };
    let all: i64 = others
        .iter()
        .map(|&k| i64::from(ends[1][k] - ends[0][k]))
        .product();
    // Leave out a gap that is only rounding.
    near.iter().map(covers).sum::<i64>() * 1000 >= all * 985
}
