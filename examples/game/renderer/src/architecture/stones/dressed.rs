//! Pieces with straight sides or turned ones: what was sawn, cast, cut or
//! pressed. A whole one is just its sides, and joints and edges are up to the
//! shader. Where something broke off, the voxels below show: their corners are
//! pulled to where matter is left, so that no cube is seen.
use super::{cell_key, unit, Skin};
use distributed_game_world::masonry::{
    turned, Cells, Form, Frame, Material, Piece, Plan, Seat, AROUND, BARK, FLUTE, LATHED, UP, V3,
};
use game_sim::grid::hash32;
use std::{collections::HashMap, f32::consts::FRAC_PI_4};

mod bars;
mod distant;
mod rolled;
mod worn;

/// No edge of a face is near (m).
pub(super) const FAR: f32 = 50.;
/// In `Skin::uv2` this marks a [`bare`] edge. It is more than any side measures.
const BARE: f32 = 128.;
/// Two blocks touch if they are no further apart, and what begins no deeper behind the
/// side of one than this goes on beside it (mm).
const TOUCH: i32 = 2;
const FLUSH: i32 = 12;
/// How far the corners of a break go to the matter that sticks out there, how
/// far into a hollow, which makes a scoop of it, and how far they stray: in
/// voxels.
const PULL: f32 = 0.45;
const FILL: f32 = 0.60;
const STRAY: f32 = 0.26;
/// Into how many parts an edge of a break is broken, and how far those stray
/// (voxels), across all of it or along the grain of wood.
const FRAYS: u32 = 4;
const FRAY: f32 = 0.34;
const SPLINTER: f32 = 0.9;
/// The most that a wall between two rooms is wide between its boards (mm).
const STUD: i16 = 160;
/// Half of a joint between two sheets of plaster (m).
const JOINT: f32 = 2e-3;
/// Flat strips that stand for a quarter of a circle at most, and for one flute.
const SIDES: u8 = 16;
const HOLLOW: u8 = 4;
/// How far a flat strip of something smaller stays within its circle (m).
const SHORT: f32 = 0.25e-3;
/// Half of the angle that a flat strip of a stone of a ring spans at most.
const BEND: f32 = 0.055;
/// The same two from far away.
const SHORT_AFAR: f32 = 12e-3;
const BEND_AFAR: f32 = 0.30;
/// Two parts of a profile that meet more steeply than this (radians) have an
/// edge between them.
const EDGE: f32 = 0.45;

/// A stretch between two edges that run up a side, as parts of its width.
struct Run {
    ends: [f32; 2],
    /// How deep it lies at both ends, and how much deeper in its middle: in
    /// parts of the radius of something round, in metres of a block.
    deep: [f32; 2],
    sag: f32,
    /// How far along the side it is moved at both ends (m).
    aside: [f32; 2],
    /// Flat strips that stand for its curve.
    strips: u8,
}

impl Run {
    /// All of a side that nothing is carved into.
    const PLAIN: Self = Self {
        ends: [0., 1.],
        deep: [0.; 2],
        sag: 0.,
        aside: [0.; 2],
        strips: 1,
    };

    fn lerp([a, b]: [f32; 2], t: f32) -> f32 {
        a + (b - a) * t
    }

    fn deep(&self, t: f32) -> f32 {
        Self::lerp(self.deep, t) + 4. * self.sag * t * (1. - t)
    }

    /// Where its flat strips begin and end.
    fn lines(&self) -> impl Iterator<Item = f32> + '_ {
        let n = f32::from(self.strips);
        (0..=self.strips).map(move |i| Self::lerp(self.ends, f32::from(i) / n))
    }

    /// What is carved into the sides of a piece across x and across y.
    fn of(seat: &Seat, far: bool) -> [Vec<Self>; 2] {
        let (short, bend) = if far {
            (SHORT_AFAR, BEND_AFAR)
        } else {
            (SHORT, BEND)
        };
        match seat.form {
            Form::Round { flutes, .. } => {
                let (n, strips, sag) = match flutes / 4 {
                    0 => {
                        let radius = 0.5e-3 * f32::from(seat.size[0].max(seat.size[1]));
                        let half = (2. * short / radius).sqrt();
                        let least = if far { 1 } else { 3 };
                        let strips = (FRAC_PI_4 / half).ceil() as u8;
                        (1, strips.clamp(least, SIDES), 0.)
                    }
                    n if far => (n, 1, 0.),
                    n => (n, HOLLOW, FLUTE),
                };
                let part = |i: u8| f32::from(i) / f32::from(n);
                [0, 1].map(|_| {
                    let run = |i| Self {
                        ends: [part(i), part(i + 1)],
                        sag,
                        strips,
                        ..Self::PLAIN
                    };
                    (0..n).map(run).collect()
                })
            }
            Form::Carved(_) => [0, 1].map(|_| {
                // A pillow is smoother than what a sculptor made.
                let of = match (seat.material, far) {
                    (Material::Glasswool, true) => 16,
                    (Material::Glasswool, false) => 8,
                    _ => 4,
                };
                vec![Self {
                    strips: (AROUND / of) as u8,
                    ..Self::PLAIN
                }]
            }),
            Form::Bars(n) => {
                let size = [1, 0].map(|k| 1e-3 * f32::from(seat.size[k]));
                // A bar is as wide as a groove, and half of one is at each end.
                // There two sides meet: at a corner that lies as far in from
                // both.
                let step = size.map(|v| 0.25 * v / f32::from(n));
                let end = 0.5 * step[0].min(step[1]);
                // Two grooves at the back of each other leave some between them.
                let deep = [0, 1].map(|k| step[k].min(0.4 * size[1 - k]));
                [0, 1].map(|k| {
                    let mut line = vec![(0., end), (step[k], 0.)];
                    for i in 0..n {
                        let from = step[k] * f32::from(4 * i + 1);
                        line.push((from + 2. * step[k], 0.));
                        line.push((from + 3. * step[k], deep[k]));
                        line.push((from + 4. * step[k], 0.));
                    }
                    // The last groove is the half one.
                    line.truncate(line.len() - 2);
                    line.push((size[k], end));
                    let run = |w: &[(f32, f32)]| Self {
                        ends: [w[0].0 / size[k], w[1].0 / size[k]],
                        deep: [w[0].1, w[1].1],
                        ..Self::PLAIN
                    };
                    let mut runs: Vec<_> = line.windows(2).map(run).collect();
                    let last = runs.len() - 1;
                    runs[0].aside[0] = end;
                    runs[last].aside[1] = -end;
                    runs
                })
            }
            // Its beds are bent, and what is between them is not.
            Form::Arc { half, .. } | Form::Stave { half, .. } => {
                let bed = Self {
                    strips: (half / bend).ceil().max(1.) as u8,
                    ..Self::PLAIN
                };
                [vec![Self::PLAIN], vec![bed]]
            }
            _ => [0, 1].map(|_| vec![Self::PLAIN]),
        }
    }
}

/// What of a flat shape lies between two values of its number `k`.
fn clip(shape: &mut Vec<V3>, k: usize, ends: [f32; 2]) {
    for (edge, sign) in ends.into_iter().zip([1., -1.]) {
        let off = |p: &V3| sign * (p[k] - edge);
        if shape.iter().all(|p| off(p) >= 0.) {
            continue;
        }
        let mut out = Vec::with_capacity(shape.len() + 1);
        for (i, p) in shape.iter().enumerate() {
            let q = &shape[(i + 1) % shape.len()];
            let (a, b) = (off(p), off(q));
            if a >= 0. {
                out.push(*p);
            }
            if a * b < 0. {
                let mut on: V3 = std::array::from_fn(|j| p[j] + (q[j] - p[j]) * a / (a - b));
                on[k] = edge;
                out.push(on);
            }
        }
        *shape = out;
    }
}

/// What a corner of a piece looks like, for `Skin`.
struct Dress<'a> {
    seat: &'a Seat,
    frame: &'a Frame,
    /// What is carved into its sides across x and across y.
    runs: [Vec<Run>; 2],
    /// Heights at which its profile bends, in voxels.
    rows: Vec<f32>,
    /// Axes of the lattice, the longest one of the piece first.
    order: [usize; 3],
    /// Which side is the [`back`] of a board.
    back: Option<(usize, u8)>,
    middle: V3,
    /// Kind, and paint or else flutes, in `Skin::uv1`.
    code: f32,
    tone: f32,
    /// The [`bare`] edges of its sides.
    bare: [[[f32; 2]; 2]; 3],
}

impl<'a> Dress<'a> {
    /// `near` are the seats that touch it.
    fn of(plan: &'a Plan, piece: &Piece, far: bool, near: &[u16]) -> Self {
        let seat = piece.seat(plan);
        let mut order = [0, 1, 2];
        order.sort_by_key(|&k| -seat.size[k]);
        let half = seat.grid.map(|n| 0.5 * f32::from(n));
        let high = f32::from(seat.grid[2]);
        // The shader finds the hollows of a shaft from how many it has.
        let paint = match seat.form {
            Form::Round { flutes, .. } if seat.paint == 0 => flutes,
            _ => seat.paint,
        };
        Self {
            seat,
            frame: plan.frame(piece),
            runs: Run::of(seat, far),
            rows: match seat.form {
                Form::Round { profile, .. } | Form::Stave { profile, .. } => {
                    profile.iter().map(|p| high * p[0]).collect()
                }
                Form::Point(from) => vec![0., high * from, high],
                Form::Carved(_) => (0..UP).map(|i| high * i as f32 / (UP - 1) as f32).collect(),
                _ => vec![0., high],
            },
            order,
            back: back(plan, seat, order[2]),
            middle: seat.point(half),
            code: f32::from(seat.material as u8) + 32. * f32::from(paint),
            tone: unit(hash32(u32::from(piece.seat) ^ 0x51ed_270b)),
            bare: bare(plan, seat, order, near),
        }
    }

    /// Whether it is steel that has one section all along it, and is straight.
    fn rolled(&self) -> bool {
        let long = usize::from(self.seat.grid[self.seat.long()]);
        let straight = self.seat.form == Form::Block && self.seat.volume() == long;
        matches!(self.seat.form, Form::Rolled(_))
            || straight && self.seat.material == Material::Steel
    }

    /// Half of what a face across `axis` measures at a height, in the order of
    /// its other two axes. Something round has no edge around it, but one can
    /// look into a pot, as far as its mouth is wide.
    fn half(&self, axis: usize, voxels: V3) -> [f32; 2] {
        let size = self.seat.size.map(|v| 0.5e-3 * f32::from(v));
        let half = |k: usize| match self.seat.form {
            Form::Round { profile, .. } if axis == 2 && self.seat.is_hollow() && voxels[2] > 0. => {
                size[k] * profile.last().map_or(1., |p| p[1])
            }
            // The end of a log has bark around it.
            Form::Round { .. } if axis == 2 && self.seat.paint == BARK => size[k],
            // One does not see where a statue was put together.
            Form::Round { .. } if k < 2 => FAR,
            Form::Carved(_) => FAR,
            // The edges of its beds are bent.
            Form::Arc { .. } if k == 2 => FAR,
            Form::Arc { inner, .. } if k == 0 => {
                let up = voxels[2] / f32::from(self.seat.grid[2]);
                size[0] * (inner + (1. - inner) * up)
            }
            Form::Stave { .. } if k == 1 => FAR,
            Form::Stave { inner, profile, .. } if k == 0 => {
                let out = if voxels[1] > 0. { 1. } else { inner };
                size[0] * out * Form::wide(profile, voxels[2] / f32::from(self.seat.grid[2]))
            }
            form if k < 2 => size[k] * form.across(k, voxels[2] / f32::from(self.seat.grid[2])),
            _ => size[k],
        };
        let mut others = self.order.into_iter().filter(|&k| k != axis);
        std::array::from_fn(|_| others.next().map_or(FAR, half))
    }

    /// Whether something at a place on it that looks this way sees a hall.
    fn looks_in(&self, plan: &Plan, at: V3, out: V3) -> bool {
        let (p, out) = (self.frame.place(at), turned(self.frame.turn, out));
        plan.shelters(std::array::from_fn(|k| p[k] + 0.09 * out[k]))
    }

    /// Where along a side across `axis` some voxels are, as a part of it. On
    /// what is round that is a part of the quarter turn.
    fn along(&self, axis: usize, voxels: f32) -> f32 {
        let part = voxels / f32::from(self.seat.grid[1 - axis]);
        match self.seat.form {
            Form::Round { .. } | Form::Carved(_) => {
                let sine = (2. * part - 1.) * std::f32::consts::FRAC_1_SQRT_2;
                0.5 + sine.asin() * std::f32::consts::FRAC_2_PI
            }
            _ => part,
        }
    }

    /// A place on a side in voxels, some part along it and so many voxels up.
    fn voxels(&self, axis: usize, side: u8, part: f32, up: f32) -> V3 {
        let part = match self.seat.form {
            Form::Round { .. } | Form::Carved(_) => {
                let sine = ((part - 0.5) * std::f32::consts::FRAC_PI_2).sin();
                0.5 + sine * std::f32::consts::FRAC_1_SQRT_2
            }
            _ => part,
        };
        let mut at = [0., 0., up];
        at[axis] = f32::from(side) * f32::from(self.seat.grid[axis]);
        at[1 - axis] = part * f32::from(self.seat.grid[1 - axis]);
        at
    }

    /// The surface of a side at a part of one of its runs.
    fn surface(&self, axis: usize, side: u8, run: &Run, t: f32, up: f32) -> V3 {
        let at = self.voxels(axis, side, Run::lerp(run.ends, t), up);
        let (mut p, deep) = (self.coat(at), run.deep(t));
        if let Form::Round { .. } = self.seat.form {
            for (p, middle) in p.iter_mut().zip(self.middle).take(2) {
                *p += (middle - *p) * deep;
            }
        } else {
            p[axis] += deep * (1. - 2. * f32::from(side));
            p[1 - axis] += Run::lerp(run.aside, t);
        }
        p
    }

    /// The flat strip of a side in which some part of it is: its run, and where
    /// on that it begins and ends.
    fn strip(&self, axis: usize, part: f32) -> (&Run, [f32; 2]) {
        let runs = &self.runs[axis];
        let run = runs.iter().find(|r| part <= r.ends[1]);
        let run = run.unwrap_or(&runs[runs.len() - 1]);
        let n = f32::from(run.strips);
        let t = (part - run.ends[0]) / (run.ends[1] - run.ends[0]);
        let i = (t * n).floor().clamp(0., n - 1.);
        (run, [i / n, (i + 1.) / n])
    }

    /// The same as [`Dress::surface`], on the flat strips that stand for it.
    fn flat(&self, axis: usize, side: u8, part: f32, up: f32) -> V3 {
        let (run, [a, b]) = self.strip(axis, part);
        let t = (part - run.ends[0]) / (run.ends[1] - run.ends[0]);
        let t = ((t - a) / (b - a)).clamp(0., 1.);
        let (p, q) = (
            self.surface(axis, side, run, a, up),
            self.surface(axis, side, run, b, up),
        );
        std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t)
    }

    /// Which side across an axis some corner lies on.
    fn rim(&self, at: V3, axis: usize) -> Option<u8> {
        let ends = [0., f32::from(self.seat.grid[axis])];
        ends.iter().position(|&v| v == at[axis]).map(|i| i as u8)
    }

    /// Where something is that is so many voxels from the lower corner.
    fn point(&self, at: V3) -> V3 {
        let side = (0..2).find_map(|k| Some((k, self.rim(at, k)?)));
        match side {
            Some((axis, side)) => self.flat(axis, side, self.along(axis, at[1 - axis]), at[2]),
            None => self.coat(at),
        }
    }

    /// A place on it. Old plaster is one coat over all of a wall, and nobody sees
    /// how it was parted: each part of it reaches to the middle of the joint.
    fn coat(&self, at: V3) -> V3 {
        let mut p = self.seat.point(at);
        if (self.seat.material, self.seat.paint) == (Material::Plasterboard, LATHED) {
            for &k in &self.order[..2] {
                let ends = [at[k] <= 0., at[k] >= f32::from(self.seat.grid[k])];
                p[k] += JOINT * (f32::from(ends[1]) - f32::from(ends[0]));
            }
        }
        p
    }

    /// How a profile widens at a height within one of its rows, by metres up
    /// and out. It is smooth where two rows meet without an edge.
    fn lean(&self, row: usize, up: f32) -> f32 {
        let Form::Round { profile, .. } = self.seat.form else {
            return 0.;
        };
        let [wide, _, high] = self.seat.size.map(|v| 1e-3 * f32::from(v));
        let of = |i: usize| {
            let ([z0, r0], [z1, r1]) = (profile[i], profile[i + 1]);
            (0.5 * wide * (r1 - r0)).atan2(high * (z1 - z0))
        };
        let own = of(row);
        let with = |i: Option<usize>| {
            let next = i.filter(|&i| i + 1 < profile.len()).map(of);
            next.filter(|v| (v - own).abs() < EDGE)
                .map_or(own, |v| 0.5 * (v + own))
        };
        let ends = [with(row.checked_sub(1)), with(Some(row + 1))];
        let [z0, z1] = [self.rows[row], self.rows[row + 1]];
        Run::lerp(ends, (up - z0) / (z1 - z0).max(1e-6))
    }

    /// Which way a side looks at a part of one of its runs.
    fn normal(&self, axis: usize, side: u8, run: &Run, t: f32, row: usize, up: f32) -> V3 {
        // A side that nothing divides goes on around its corners.
        let [least, most] = if run.ends == [0., 1.] {
            [-1., 2.]
        } else {
            [0., 1.]
        };
        let on = |t: f32| self.surface(axis, side, run, t.clamp(least, most), up);
        let (p, q) = (on(t - 0.02), on(t + 0.02));
        let across: V3 = std::array::from_fn(|k| q[k] - p[k]);
        let high = if let Form::Round { .. } = self.seat.form {
            let (sin, cos) = self.lean(row, up).sin_cos();
            let p = on(t);
            let [x, y] = [0, 1].map(|k| p[k] - self.middle[k]);
            let far = x.hypot(y).max(1e-6);
            [sin * x / far, sin * y / far, cos]
        } else {
            let at = |z: f32| self.surface(axis, side, run, t, z);
            // The bend of a stave is smooth, and so are folds.
            let next = |row: usize| self.rows[row.min(self.rows.len() - 1)];
            let (low, top) = match self.seat.form {
                Form::Stave { .. } | Form::Carved(_) if up <= self.rows[row] => {
                    (next(row.max(1) - 1), next(row + 1))
                }
                Form::Stave { .. } | Form::Carved(_) if up >= self.rows[row + 1] => {
                    (next(row), next(row + 2))
                }
                _ => (next(row), next(row + 1)),
            };
            let (p, q) = (at(low), at(top));
            std::array::from_fn(|k| q[k] - p[k])
        };
        let sign = if (axis == 0) == (side == 1) { 1. } else { -1. };
        norm(cross(across, high).map(|v| sign * v))
    }

    /// Put a corner into a skin, on a face across `axis` of its box or on a
    /// break. Its number.
    fn corner(
        &self,
        skin: &mut Skin,
        inside: bool,
        axis: Option<usize>,
        (at, p): (V3, V3),
        fresh: f32,
    ) -> u32 {
        let number = skin.positions.len() as u32 / 3;
        let [x, y, z] = self.frame.place(p);
        let [a, b, c] = self.order.map(|k| p[k] - self.middle[k]);
        let half = axis.map_or([FAR; 2], |k| {
            let (half, bare) = (self.half(k, at), self.bare[k][usize::from(at[k] > 0.)]);
            [0, 1].map(|i| half[i] + bare[i])
        });
        // Which axis of the piece the face is across, from 1 on.
        let face = axis.and_then(|k| self.order.iter().position(|&o| o == k));
        let face = face.map_or(4., |k| k as f32 + 1.);
        skin.positions.extend([x, z, y]);
        skin.uv.extend([a, b]);
        skin.uv1.extend([c, self.code + 8192. * face]);
        skin.uv2.extend(half);
        let up = if inside { -1. } else { 0. };
        // Where it is not broken, less than 0: how deep it lies in a fold.
        let deep = match self.seat.form {
            // A pillow has none.
            Form::Carved(relief)
                if fresh == 0.
                    && self.seat.material != Material::Glasswool
                    && axis.is_some_and(|k| k < 2) =>
            {
                let [x, y] = [0, 1].map(|k| p[k] - self.middle[k]);
                relief.hollow([x, y], at[2] / f32::from(self.seat.grid[2]))
            }
            _ => 0.,
        };
        skin.colors.extend([self.tone, z, up, fresh - deep]);
        number
    }

    /// The places between two corners where an edge on a side goes from one flat
    /// strip of it to the next.
    fn bends(&self, [a, b]: [Corner; 2], out: &mut Vec<Corner>) {
        let rim = |k: &usize| a.0[*k] == b.0[*k] && self.rim(a.0, *k).is_some();
        let Some(axis) = (0..2).find(rim) else {
            return;
        };
        let side = u8::from(a.0[axis] > 0.);
        let [from, to] = [a, b].map(|c| [self.along(axis, c.0[1 - axis]), c.0[2], c.1]);
        let strips = self.runs[axis].iter().flat_map(Run::lines);
        let lines = strips.map(|v| (0, v));
        let mut at: Vec<f32> = lines
            .chain(self.rows.iter().map(|&v| (1, v)))
            .map(|(k, line)| (line - from[k]) / (to[k] - from[k]))
            .filter(|t| (1e-4..1. - 1e-4).contains(t))
            .collect();
        at.sort_by(f32::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        out.extend(at.into_iter().map(|t| {
            let [part, up, fresh]: V3 = std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t);
            (self.voxels(axis, side, part, up), fresh)
        }));
    }
}

impl Dress<'_> {
    /// Corners between two at the rim of a break, as nothing breaks along a
    /// straight line, and wood in splinters. Both faces that meet there get the
    /// same ones.
    fn frays(&self, [a, b]: [Corner; 2], out: &mut Vec<Corner>) {
        let rims = |c: &Corner| [0, 1, 2].map(|k| self.rim(c.0, k));
        let (p, q) = (rims(&a), rims(&b));
        let on = (0..3).filter(|&k| p[k].is_some() && p[k] == q[k]);
        if a.1.min(b.1) <= 0. || on.count() != 1 || self.seat.form != Form::Block {
            return;
        }
        let turned = a.0.map(f32::to_bits) > b.0.map(f32::to_bits);
        let ends = if turned { [b, a] } else { [a, b] };
        let key = ends
            .iter()
            .flat_map(|c| c.0)
            .fold(7, |key, v| hash32(key ^ v.to_bits()));
        let wood = self.seat.material.is_wood();
        let part = |i: u32| {
            let roll = |k: u32| unit(hash32(key ^ (16 * i + k))) - 0.5;
            let t = (i as f32 + 0.5 * roll(3)) / FRAYS as f32;
            let at = std::array::from_fn(|k| {
                let at = ends[0].0[k] + (ends[1].0[k] - ends[0].0[k]) * t;
                let far = match (wood, k == self.order[0]) {
                    _ if p[k].is_some() && p[k] == q[k] => return at,
                    (true, true) => SPLINTER,
                    (true, false) => 0.,
                    (false, _) => FRAY,
                };
                let to = at + far * roll(k as u32);
                to.clamp(0.02, f32::from(self.seat.grid[k]) - 0.02)
            });
            (at, a.1.min(b.1))
        };
        let parts = (1..FRAYS).map(part);
        if turned {
            out.extend(parts.rev());
        } else {
            out.extend(parts);
        }
    }

    /// One side of a whole piece: whether it is in a hall, and its corners.
    fn whole(&self, plan: &Plan, axis: usize, side: u8) -> (bool, [Corner; 4]) {
        let grid = self.seat.grid.map(f32::from);
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let on = |i: f32, j: f32| {
            let mut at = [0.; 3];
            at[axis] = f32::from(side) * grid[axis];
            (at[a], at[b]) = (i * grid[a], j * grid[b]);
            at
        };
        let inside = within(plan, self, self.seat.point(on(0.5, 0.5)), (axis, side));
        let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        (inside, corners.map(|[i, j]| (on(i, j), 0.)))
    }

    /// The lower or upper side of a whole piece, in parts that are flat.
    fn flats(&self, side: [Corner; 4]) -> Vec<[Corner; 4]> {
        let (Form::Arc { .. } | Form::Stave { .. }) = self.seat.form else {
            return vec![side];
        };
        let wide = f32::from(self.seat.grid[0]);
        let lines: Vec<_> = self.runs[1][0].lines().map(|t| t * wide).collect();
        let part = |x: &[f32]| {
            let mut part = side;
            for (corner, x) in part.iter_mut().zip([x[0], x[1], x[1], x[0]]) {
                corner.0[0] = x;
            }
            part
        };
        lines.windows(2).map(part).collect()
    }
}

/// Of a face: where it is in voxels, and how fresh a break is there.
type Corner = (V3, f32);

/// The side of a board across its thin axis where another one lines the other
/// face of the same wall, with only studs between them.
fn back(plan: &Plan, seat: &Seat, thin: usize) -> Option<(usize, u8)> {
    if seat.material != Material::Plasterboard {
        return None;
    }
    let [lo, hi] = seat.ends();
    let opposite = |it: &Seat| {
        let [a, b] = it.ends();
        // One that meets it in a corner is no less near, but stands across.
        let along = |k: usize| b[k] - a[k] >= b[thin] - a[thin];
        let covers = (0..3).all(|k| k == thin || a[k] < hi[k] && b[k] > lo[k] && along(k));
        let gaps = [(lo, b), (a, hi)].map(|(to, from)| to[thin].saturating_sub(from[thin]));
        let near = gaps.iter().position(|gap| (1..=STUD).contains(gap));
        near.filter(|_| covers && it.frame == seat.frame && it.material == seat.material)
    };
    let side = plan.seats.iter().find_map(opposite)?;
    Some((thin, side as u8))
}

/// Whether a face looks into one of the halls. The back of a board that lines a
/// wall does not, although a hall begins between the studs.
fn within(plan: &Plan, dress: &Dress, at: V3, (axis, side): (usize, u8)) -> bool {
    let mut out = [0.; 3];
    out[axis] = 2. * f32::from(side) - 1.;
    dress.back != Some((axis, side)) && dress.looks_in(plan, at, out)
}

pub(super) fn cross(u: V3, v: V3) -> V3 {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

pub(super) fn norm(v: V3) -> V3 {
    let far = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    v.map(|v| v / far)
}

/// How much the inner corner of a break on a side across `axis` is one of the
/// steps of an edge that runs aslant, from 0 to 1: whether the edge turns around
/// a corner that sticks out at both ends of it. Such a corner comes out as far
/// as the others go in, and the steps are gone.
fn step(corner: [i32; 3], axis: usize, void: V3, gone: impl Fn([i32; 3]) -> bool) -> f32 {
    let way = void.map(|v| if v > 0. { 1 } else { -1 });
    let turns = |along: usize, across: usize| {
        let mut next: [i32; 3] = std::array::from_fn(|k| corner[k] + (way[k] - 1) / 2);
        next[along] += way[along];
        let on = gone(next);
        next[across] -= way[across];
        on && gone(next)
    };
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    0.5 * (f32::from(turns(a, b)) + f32::from(turns(b, a)))
}

impl Skin {
    /// A piece, or what is left of it, without the sides of its box that
    /// something `buries`.
    pub(super) fn dress(
        &mut self,
        plan: &Plan,
        piece: &Piece,
        far: bool,
        near: &[u16],
        buries: impl Fn(usize, u8) -> bool,
    ) {
        let dress = Dress::of(plan, piece, far, near);
        if dress.rolled() {
            self.rolled(plan, piece, &dress);
        } else if piece.cells.count() == dress.seat.volume() {
            let shown = (0..3).flat_map(|k| [(k, 0), (k, 1)]);
            let shown: Vec<_> = shown.filter(|&(k, side)| !buries(k, side)).collect();
            if !far && self.worn(plan, &dress, &shown) {
                return;
            }
            // Those that lie flat need what the others do not: their normals.
            for &(axis, side) in shown.iter().filter(|s| s.0 < 2) {
                let (inside, corners) = dress.whole(plan, axis, side);
                self.side(plan, &dress, inside, axis, side, &corners);
            }
            let (first, from) = (self.positions.len() / 3, self.indices.len());
            for &(axis, side) in shown.iter().filter(|s| s.0 == 2) {
                let (inside, corners) = dress.whole(plan, axis, side);
                let mut shared = HashMap::new();
                for corners in dress.flats(corners) {
                    self.facet(&dress, corners, side, |skin, at, fresh| {
                        *shared.entry(at.map(f32::to_bits)).or_insert_with(|| {
                            dress.corner(skin, inside, Some(axis), (at, dress.point(at)), fresh)
                        })
                    });
                }
            }
            self.smooth(first, from);
        } else {
            self.broken(plan, piece, &dress, buries);
            if dress.seat.material == Material::Reinforced {
                self.bars(plan, piece);
            }
        }
    }

    /// Some of a side across x or across y, on the flat strips that stand for
    /// it.
    fn side(
        &mut self,
        plan: &Plan,
        dress: &Dress,
        inside: bool,
        axis: usize,
        side: u8,
        of: &[Corner],
    ) {
        let of = of
            .iter()
            .map(|(at, fresh)| [dress.along(axis, at[1 - axis]), at[2], *fresh]);
        let mut of: Vec<V3> = of.collect();
        if of.len() > 4 {
            // Around its middle, as its rim goes in and out.
            let count = of.len() as f32;
            let middle = std::array::from_fn(|k| of.iter().map(|p| p[k]).sum::<f32>() / count);
            of.push(of[0]);
            of.insert(0, middle);
        }
        let far = |k: usize| {
            let along = of.iter().map(|p| p[k]);
            along.fold([f32::MAX, f32::MIN], |[a, b], v| [a.min(v), b.max(v)])
        };
        let (wide, high) = (far(0), far(1));
        for run in &dress.runs[axis] {
            let lines: Vec<_> = run.lines().collect();
            for (i, ends) in lines.windows(2).enumerate() {
                if ends[1] <= wide[0] || ends[0] >= wide[1] {
                    continue;
                }
                let strips = f32::from(run.strips);
                let on = [i as f32 / strips, (i + 1) as f32 / strips];
                for (row, rows) in dress.rows.windows(2).enumerate() {
                    if rows[1] <= high[0] || rows[0] >= high[1] {
                        continue;
                    }
                    let mut shape = of.to_vec();
                    clip(&mut shape, 0, [ends[0], ends[1]]);
                    clip(&mut shape, 1, [rows[0], rows[1]]);
                    let numbers = shape.into_iter().map(|[part, up, fresh]| {
                        let t = (part - ends[0]) / (ends[1] - ends[0]);
                        let [p, q] = on.map(|t| dress.surface(axis, side, run, t, up));
                        let [m, n] = on.map(|t| dress.normal(axis, side, run, t, row, up));
                        let mix = |a: V3, b: V3| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
                        let at = dress.voxels(axis, side, part, up);
                        let (p, out) = (mix(p, q), norm(mix(m, n)));
                        // Something round turns from the room to the wall.
                        let inside = match dress.seat.form {
                            Form::Round { .. } => dress.looks_in(plan, p, out),
                            _ => inside,
                        };
                        let number = dress.corner(self, inside, Some(axis), (at, p), fresh);
                        let [x, y, up] = turned(dress.frame.turn, out);
                        self.normals.extend([x, up, y]);
                        if !inside {
                            self.colors[4 * number as usize + 2] = up.max(0.);
                        }
                        number
                    });
                    let mut numbers: Vec<_> = numbers.collect();
                    // The edge between its two triangles goes along a fold.
                    let alike = |a: usize, b: usize| {
                        let [p, q] = [a, b].map(|i| 3 * numbers[i] as usize);
                        (0..3)
                            .map(|k| self.normals[p + k] * self.normals[q + k])
                            .sum::<f32>()
                    };
                    if numbers.len() == 4 && alike(1, 3) > alike(0, 2) + 1e-3 {
                        numbers.rotate_left(1);
                    }
                    self.fan(&numbers, side == 1);
                }
            }
        }
    }

    /// Triangles between corners that go around a face.
    fn fan(&mut self, corners: &[u32], far: bool) {
        for pair in corners.windows(2).skip(1) {
            let [p, q, r] = [corners[0], pair[0], pair[1]];
            self.indices.extend(if far { [p, r, q] } else { [p, q, r] });
        }
    }

    /// A face whose edges follow the sides that they lie on.
    fn facet(
        &mut self,
        dress: &Dress,
        corners: [Corner; 4],
        side: u8,
        mut put: impl FnMut(&mut Self, V3, f32) -> u32,
    ) {
        let mut around = Vec::with_capacity(4);
        for i in 0..4 {
            let edge = [corners[i], corners[(i + 1) % 4]];
            around.push(edge[0]);
            dress.bends(edge, &mut around);
            dress.frays(edge, &mut around);
        }
        let mut numbers: Vec<_> = around.iter().map(|&(at, f)| put(self, at, f)).collect();
        if numbers.len() > 4 {
            // Around its middle, as it may be a whole disc.
            let middle = std::array::from_fn(|k| corners.iter().map(|c| 0.25 * c.0[k]).sum());
            let fresh = corners.iter().map(|c| 0.25 * c.1).sum();
            numbers.insert(0, put(self, middle, fresh));
            numbers.push(numbers[1]);
        }
        self.fan(&numbers, side == 1);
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
        let within_grid = |c: [i32; 3]| (0..3).all(|k| (0..grid[k]).contains(&c[k]));
        let has = |cells: &Cells, c: [i32; 3]| {
            within_grid(c) && cells.has((c[0] + grid[0] * (c[1] + grid[1] * c[2])) as usize)
        };
        let left = |c| has(&piece.cells, c);
        // Broken off just now, or long before it was built into this.
        let lost = |c| has(&seat.cells, c) && !left(c);
        let gone = |c| within_grid(c) && !left(c);
        let key = hash32(u32::from(piece.seat));
        // Where a corner went, and how fresh the break is next to it.
        let place = |corner: [i32; 3]| -> Corner {
            let mut new = 0;
            // Of what is left around it and of what is gone: how much, and where.
            let mut around = [([0.; 3], 0.); 2];
            for i in 0..8 {
                let side: [i32; 3] = std::array::from_fn(|k| (i >> k & 1) - 1);
                let cell = std::array::from_fn(|k| corner[k] + side[k]);
                new += i32::from(lost(cell));
                if within_grid(cell) {
                    let (sum, count): &mut (V3, f32) = &mut around[usize::from(gone(cell))];
                    *count += 1.;
                    for (sum, side) in sum.iter_mut().zip(side) {
                        *sum += side as f32 + 0.5;
                    }
                }
            }
            let [(left, whole), (void, none)] = around;
            let on_side = |k: usize| corner[k] == 0 || corner[k] == grid[k];
            let side = (0..3).find(|&k| on_side(k));
            // On a side of the piece a break is as wide as what went.
            let hollow = whole > none && side.is_none();
            let step = match side {
                Some(axis) if (whole, none) == (3., 1.) => step(corner, axis, void, gone),
                _ => 0.,
            };
            let at = std::array::from_fn(|k| {
                let at = corner[k] as f32;
                // What was a side of the piece still is one.
                if none == 0. || on_side(k) {
                    return at;
                }
                let stray = 2. * unit(cell_key(corner, 11 + k as u32) ^ key) - 1.;
                let long = seat.material.is_wood() && k == dress.order[0];
                if hollow && !long {
                    return at + FILL * void[k] / none + 0.5 * STRAY * stray;
                }
                let to = if step > 0. {
                    step * void[k]
                } else {
                    left[k] / f32::max(whole, 1.)
                };
                at + PULL * to + stray * if long { 0.46 } else { STRAY }
            });
            (at, if new > 0 { 0.4 } else { 0. })
        };
        let mut flat = Vec::new();
        for i in piece.cells.iter() {
            let cell = seat.voxel(i).map(i32::from);
            for (axis, side) in (0..3).flat_map(|k| [(k, 0_u8), (k, 1)]) {
                let mut next = cell;
                next[axis] += 2 * i32::from(side) - 1;
                let rim = !within_grid(next);
                if left(next) || rim && buries(axis, side) {
                    continue;
                }
                let inside = within(plan, dress, seat.middle(i), (axis, side));
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let corners = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[i, j]| {
                    let mut c = cell;
                    c[axis] += i32::from(side);
                    c[a] += i;
                    c[b] += j;
                    place(c)
                });
                if rim && axis < 2 {
                    let mut around = Vec::with_capacity(4);
                    for i in 0..4 {
                        around.push(corners[i]);
                        dress.frays([corners[i], corners[(i + 1) % 4]], &mut around);
                    }
                    self.side(plan, dress, inside, axis, side, &around);
                } else {
                    flat.push((corners, axis, side, inside, rim, lost(next)));
                }
            }
        }
        let mut shared = HashMap::new();
        let (first, from) = (self.positions.len() / 3, self.indices.len());
        for (corners, axis, side, inside, rim, new) in flat {
            // Corners belong to one end, or all of the break to each other.
            let sheet = if rim { usize::from(side) } else { 2 };
            self.facet(dress, corners, side, |skin, at, fresh| {
                *shared
                    .entry((at.map(f32::to_bits), sheet))
                    .or_insert_with(|| {
                        let fresh = if new { 1. } else { fresh };
                        let axis = rim.then_some(axis);
                        dress.corner(skin, inside, axis, (at, dress.point(at)), fresh)
                    })
            });
        }
        self.smooth(first, from);
    }
}

/// Edges of a block along which nothing was laid, so that there is no mortar: for each
/// side of it, along the other two axes in the order of their length, [`BARE`] at the lower
/// end and twice that at the upper one.
fn bare(plan: &Plan, seat: &Seat, order: [usize; 3], near: &[u16]) -> [[[f32; 2]; 2]; 3] {
    if seat.form != Form::Block || !(seat.material.is_stone() || seat.material.is_wood()) {
        return Default::default();
    }
    let ends = seat.ends().map(|p| p.map(i32::from));
    let near = near.iter().map(|&i| &plan.seats[usize::from(i)]);
    let near = near.filter(|it| it.frame == seat.frame);
    let near: Vec<_> = near.map(|it| it.ends().map(|p| p.map(i32::from))).collect();
    let edge = |axis: usize, side: usize, along: usize, end: usize| {
        // Never through a thin one.
        let deep = FLUSH.min((ends[1][axis] - ends[0][axis]) / 2);
        let inner = ends[side][axis] + [deep, -deep][side];
        let third = 3 - axis - along;
        near.iter().all(|it| {
            (it[1 - end][along] - ends[end][along]).abs() > TOUCH
                || !(it[0][axis]..=it[1][axis]).contains(&inner)
                || it[0][third] >= ends[1][third]
                || it[1][third] <= ends[0][third]
        })
    };
    std::array::from_fn(|axis| {
        [0, 1].map(|side| {
            let mut others = order.into_iter().filter(|&k| k != axis);
            std::array::from_fn(|_| {
                let along = others.next().expect("two are left");
                let bare = [0, 1].map(|end| f32::from(u8::from(edge(axis, side, along, end))));
                BARE * (bare[0] + 2. * bare[1])
            })
        })
    })
}

/// For each side of a whole piece whether others that are whole hide all of it.
pub(super) fn buried(
    plan: &Plan,
    seat: &Seat,
    near: &[u16],
    whole: &[bool],
    axis: usize,
    side: u8,
) -> bool {
    let round = matches!(seat.form, Form::Round { .. });
    if !seat.form.is_box() && !(round && axis == 2) {
        return false;
    }
    let ends = seat.ends().map(|p| p.map(i32::from));
    let plane = ends[usize::from(side)][axis];
    let others = [(axis + 1) % 3, (axis + 2) % 3];
    let area = |sides: [i32; 2]| i64::from(sides[0].max(0)) * i64::from(sides[1].max(0));
    let all = area(others.map(|k| ends[1][k] - ends[0][k]));
    let covers = |&other: &u16| -> i64 {
        let it = &plan.seats[usize::from(other)];
        let hides = it.frame == seat.frame
            && !it.is_clear()
            && it.cells.count() == it.volume()
            && whole[usize::from(other)];
        let [lo, hi] = it.ends().map(|p| p.map(i32::from));
        if !hides || ([hi, lo][usize::from(side)][axis] - plane).abs() > 1 {
            return 0;
        }
        match (seat.form, it.form) {
            (_, Form::Block) => area(others.map(|k| hi[k].min(ends[1][k]) - lo[k].max(ends[0][k]))),
            // The next drum of a column.
            (Form::Round { profile: own, .. }, Form::Round { profile: its, .. }) => {
                let far = |p: &[[f32; 2]], side: u8, wide: i32| {
                    let end = if side == 1 { p.last() } else { p.first() };
                    end.map_or(0., |p| p[1]) * wide as f32
                };
                let within = far(own, side, ends[1][0] - ends[0][0])
                    < 1.02 * far(its, 1 - side, hi[0] - lo[0]);
                let same = others.map(|k| lo[k] + hi[k] - ends[0][k] - ends[1][k]) == [0, 0];
                all * i64::from(within && same)
            }
            _ => 0,
        }
    };
    // Leave out a gap that is only rounding.
    near.iter().map(covers).sum::<i64>() * 1000 >= all * 985
}
