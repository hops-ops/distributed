//! Where pieces touch, and the joints there.
use super::Material::Oak;
use super::{
    cross, dot,
    material::{DRY, PAPER},
    turned, Bond, Breaks, Piece, Plan, Seat, GROUND, MORTAR, NEAR, V3,
};

/// What is between two pieces that touch, or below one on the ground.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    /// Places in [`Cluster::pieces`](super::Cluster::pieces). The second one may
    /// be [`GROUND`].
    pub of: [u16; 2],
    /// Which of the two only lies on the other, and cannot hold it up.
    pub lies: Option<usize>,
    pub bond: &'static Bond,
    /// Straight across it, then along it both ways. The first one points out of
    /// the first piece.
    pub axes: [V3; 3],
    /// Middle of the contact, as it was built.
    pub center: V3,
    /// m²
    pub area: f32,
    /// Second moment of the area about each of its axes (m⁴). The first one is
    /// the polar one.
    pub(super) moment: V3,
    /// Reach of the contact from its middle along each of its axes (m).
    pub(super) reach: V3,
    /// Work that it still takes to part it (J).
    pub left: f32,
    /// Force and moment that it passes on, on the axes of the room (N, Nm).
    pub(super) force: [f64; 6],
}

/// Some of a contact: its middle and its size along each axis of the lattice,
/// 0 across itself (m).
type Patch = (V3, V3);

/// The faces across one axis of a lattice, and which way most of them look.
struct Faces {
    axis: usize,
    normal: V3,
    all: Vec<Patch>,
}

/// How far apart two faces of one lattice may be that touch (mm).
pub(super) const FLUSH: i32 = 1;
/// How finely a face is felt out, and how far behind it something may be (m).
/// Where something was laid by eye a gap may be wider.
const FINE: f32 = 0.06;
const BEHIND: f32 = 0.008;
const GAP: f32 = 0.035;

/// Which of two pieces feels for the other. It is the same one whichever of them
/// was laid first, and so is the joint.
pub(super) fn feels(plan: &Plan, of: [&Piece; 2]) -> usize {
    let [a, b] = of.map(|p| (p.seat(plan).frame, p.seat));
    usize::from(a <= b)
}

/// The joint between two pieces, if they touch and something holds them.
pub(super) fn between(
    plan: &Plan,
    of: [&Piece; 2],
    places: [u16; 2],
    felt: &mut Felt,
) -> Option<Joint> {
    let seats = of.map(|p| p.seat(plan));
    let cracked = of[0].seat == of[1].seat;
    let breaks = seats[0].breaks();
    if cracked && !matches!(breaks, Breaks::Crumbles | Breaks::Chunks)
        || !near(plan, seats[0], seats[1], FLUSH)
    {
        return None;
    }
    let same = seats[0].frame == seats[1].frame;
    let joint = if same && seats.iter().all(|s| s.form.is_box()) {
        flush(of, seats).and_then(|faces| joint(plan, of[0], &faces))
    } else {
        let i = feels(plan, of);
        let (from, to, seat) = (of[i], of[1 - i], seats[1 - i]);
        let out = if i == 0 { 1. } else { -1. };
        let (own, its) = (plan.frame(from), plan.frame(to));
        // From the lattice of the one to that of the other.
        let over = |p: V3| its.find(own.place(p));
        let zero = over([0.; 3]);
        let axes: [V3; 3] = std::array::from_fn(|i| {
            let mut one = [0.; 3];
            one[i] = 1.;
            let end = over(one);
            std::array::from_fn(|k| end[k] - zero[k])
        });
        let [a, b, c] = axes;
        let there = |[x, y, z]: V3| {
            let p = [
                zero[0] + x * a[0] + y * b[0] + z * c[0],
                zero[1] + x * a[1] + y * b[1] + z * c[1],
                zero[2] + x * a[2] + y * b[2] + z * c[2],
            ];
            seat.find(p).is_some_and(|i| to.cells.has(i))
        };
        // The box around the other one, as the first one sees it.
        let ends = seat.ends().map(|p| p.map(|v| 1e-3 * f32::from(v)));
        let mut around = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        for corner in 0..8 {
            let p = std::array::from_fn(|k| ends[corner >> k & 1][k]);
            let p = own.find(its.place(p));
            for k in 0..3 {
                around[0][k] = around[0][k].min(p[k] - GAP);
                around[1][k] = around[1][k].max(p[k] + GAP);
            }
        }
        let gap = seats.iter().any(|s| s.is_rough());
        // Not through something thin.
        let thin = seat.size.into_iter().fold(i16::MAX, i16::min);
        let middle = 0.5e-3 * f32::from(thin);
        let behind = [BEHIND.min(middle), if gap { GAP } else { BEHIND }];
        feel(felt.of(plan, from, places[i]), around, behind, there).and_then(|faces| {
            let normal = faces.normal.map(|v| out * v);
            joint(plan, from, &Faces { normal, ..faces })
        })
    }?;
    // Whether two timbers lie side by side.
    let [a, b] = seats.map(|s| plan.along(s, s.long()));
    let same = dot(a, b).abs() > 0.9;
    let oak = seats.iter().all(|s| s.material == Oak);
    let on_top = joint.axes[0][2].abs() > 0.7;
    let bond = match breaks {
        // Paper goes over the crack in a sheet. The upper part of a stone stays on
        // the lower one.
        Breaks::Crumbles if cracked => &PAPER,
        _ if cracked => on_top.then_some(&DRY)?,
        _ => {
            let side_by_side = oak && same && dot(a, joint.axes[0]).abs() < 0.7;
            Bond::between(seats[0], seats[1], on_top, side_by_side)?
        }
    };
    let [a, b] = of.map(|p| p.center(plan)[2]);
    Some(Joint {
        lies: (!bond.lifts()).then_some(usize::from(a < b)),
        ..joint.with(places, bond)
    })
}

/// The joint of a piece with the ground.
pub(super) fn ground(plan: &Plan, piece: &Piece, place: u16) -> Option<Joint> {
    let seat = piece.seat(plan);
    if !plan.is_lowest(seat) {
        return None;
    }
    let cell = seat.cell();
    let foot = piece.cells.iter().filter(|&i| seat.voxel(i)[2] == 0);
    let faces: Vec<Patch> = foot
        .map(|i| {
            let [x, y, z] = seat.middle(i);
            ([x, y, z - 0.5 * cell[2]], [cell[0], cell[1], 0.])
        })
        .collect();
    let faces = Faces {
        axis: 2,
        normal: [0., 0., -1.],
        all: faces,
    };
    Some(joint(plan, piece, &faces)?.with([place, GROUND], &MORTAR))
}

/// The faces that two blocks of one lattice share, on the axis across which
/// most of them are, as the first one sees them.
fn flush([a, b]: [&Piece; 2], [s, t]: [&Seat; 2]) -> Option<Faces> {
    // Edges of the voxels along an axis (mm).
    let edge = |s: &Seat, k: usize, i: u8| {
        f32::from(s.at[k]) + f32::from(s.size[k]) * f32::from(i) / f32::from(s.grid[k])
    };
    let whole = |p: &Piece, s: &Seat| p.cells.count() == s.volume();
    // Their area, how much more of it looks up the axis than down, and the faces.
    let mut found: [(f32, f32, Vec<Patch>); 3] = Default::default();
    for axis in 0..3 {
        let across = [(axis + 1) % 3, (axis + 2) % 3];
        for (one, other, p, q, out) in [(s, t, a, b, 1.), (t, s, b, a, -1.)] {
            // The top of one against the foot of the other.
            let mut add = |from: [f32; 2], to: [f32; 2], plane: f32| {
                if (0..2).any(|i| to[i] - from[i] < 1.) {
                    return;
                }
                let (mut middle, mut size) = ([plane * 1e-3; 3], [0.; 3]);
                for (i, &k) in across.iter().enumerate() {
                    middle[k] = 0.5e-3 * (from[i] + to[i]);
                    size[k] = 1e-3 * (to[i] - from[i]);
                }
                let area = size[across[0]] * size[across[1]];
                found[axis].0 += area;
                found[axis].1 += out * area;
                found[axis].2.push((middle, size));
            };
            if whole(p, one) && whole(q, other) {
                let plane = one.at[axis] + one.size[axis];
                if (i32::from(plane) - i32::from(other.at[axis])).abs() <= FLUSH {
                    let ends = |s: &Seat, k: usize| [s.at[k], s.at[k] + s.size[k]].map(f32::from);
                    let from = across.map(|k| ends(one, k)[0].max(ends(other, k)[0]));
                    let to = across.map(|k| ends(one, k)[1].min(ends(other, k)[1]));
                    add(from, to, f32::from(plane));
                }
                continue;
            }
            // Which layer of the other one begins at each of this one's.
            let layers = |i: u8| {
                let plane = edge(one, axis, i + 1);
                (0..other.grid[axis])
                    .find(|&j| (edge(other, axis, j) - plane).abs() <= FLUSH as f32)
                    .map(|j| (j, plane))
            };
            let met: Vec<_> = (0..one.grid[axis]).map(layers).collect();
            if met.iter().all(Option::is_none) {
                continue;
            }
            for i in p.cells.iter() {
                let v = one.voxel(i);
                let Some((layer, plane)) = met[usize::from(v[axis])] else {
                    continue;
                };
                let from = across.map(|k| edge(one, k, v[k]));
                let to = across.map(|k| edge(one, k, v[k] + 1));
                let range = |i: usize| {
                    let k = across[i];
                    let of = |mm: f32| {
                        (mm - f32::from(other.at[k])) / f32::from(other.size[k])
                            * f32::from(other.grid[k])
                    };
                    let last = f32::from(other.grid[k]);
                    let ends = [of(from[i]).floor(), of(to[i]).ceil()];
                    let [lo, hi] = ends.map(|v| v.clamp(0., last) as u8);
                    lo..hi
                };
                for m in range(0) {
                    for n in range(1) {
                        let mut w = [0; 3];
                        (w[axis], w[across[0]], w[across[1]]) = (layer, m, n);
                        if q.cells.has(other.index(w)) {
                            let lo = across.map(|k| edge(other, k, w[k]));
                            let hi = across.map(|k| edge(other, k, w[k] + 1));
                            add(
                                std::array::from_fn(|i| from[i].max(lo[i])),
                                std::array::from_fn(|i| to[i].min(hi[i])),
                                plane,
                            );
                        }
                    }
                }
            }
        }
    }
    let axis = (0..3).max_by(|&a, &b| found[a].0.total_cmp(&found[b].0))?;
    let mut normal = [0.; 3];
    normal[axis] = 1_f32.copysign(found[axis].1);
    Some(Faces {
        axis,
        normal,
        all: std::mem::take(&mut found[axis].2),
    })
}

/// A bit of the outside of a piece: where it is, which way it looks there, and
/// how large it is.
struct Spot {
    axis: usize,
    up: bool,
    at: V3,
    out: V3,
    size: V3,
}

/// The outside of the piece that was felt out last. It touches several others.
#[derive(Default)]
pub(super) struct Felt {
    place: Option<u16>,
    outside: Vec<Spot>,
    /// How many there were on all pieces so far.
    pub spots: usize,
}

impl Felt {
    fn of(&mut self, plan: &Plan, piece: &Piece, place: u16) -> &[Spot] {
        if self.place != Some(place) {
            self.place = Some(place);
            self.outside.clear();
            self.feel(piece.seat(plan), piece);
            self.spots += self.outside.len();
        }
        &self.outside
    }

    fn feel(&mut self, seat: &Seat, piece: &Piece) {
        let cell = seat.cell();
        for i in piece.cells.iter() {
            let v = seat.voxel(i);
            for axis in 0..3 {
                let across = [(axis + 1) % 3, (axis + 2) % 3];
                let parts = across.map(|k| (cell[k] / FINE).ceil().max(1.));
                let mut size = [0.; 3];
                for (i, &k) in across.iter().enumerate() {
                    size[k] = cell[k] / parts[i];
                }
                for up in [false, true] {
                    let mut next = v;
                    next[axis] = (v[axis] + 2 * u8::from(up)).wrapping_sub(1);
                    if next[axis] < seat.grid[axis] && piece.cells.has(seat.index(next)) {
                        continue;
                    }
                    let sign = if up { 1. } else { -1. };
                    for part in 0..(parts[0] * parts[1]) as usize {
                        let mut on = v.map(f32::from);
                        on[axis] += f32::from(u8::from(up));
                        let place = [part % parts[0] as usize, part / parts[0] as usize];
                        for (i, &k) in across.iter().enumerate() {
                            on[k] += (place[i] as f32 + 0.5) / parts[i];
                        }
                        let at = seat.point(on);
                        // Straight out of it, whichever way that is once it is bent.
                        let mut out = [0.; 3];
                        out[axis] = sign;
                        if !seat.form.is_box() {
                            on[axis] -= 0.02 * sign;
                            let within = seat.point(on);
                            let d: V3 = std::array::from_fn(|k| at[k] - within[k]);
                            let long = dot(d, d).sqrt().max(1e-9);
                            out = d.map(|v| v / long);
                        }
                        self.outside.push(Spot {
                            axis,
                            up,
                            at,
                            out,
                            size,
                        });
                    }
                }
            }
        }
    }
}

/// The spots behind which something is `there`, on the axis across which most of
/// them are. It is nowhere else than `around`.
fn feel(
    spots: &[Spot],
    around: [V3; 2],
    behind: [f32; 2],
    there: impl Fn(V3) -> bool,
) -> Option<Faces> {
    // Their area, how much more of it looks up the axis than down, the axis there,
    // and the faces.
    let mut found: [(f32, f32, V3, Vec<Patch>); 3] = Default::default();
    let [lo, hi] = around;
    let close = |s: &&Spot| (0..3).all(|k| s.at[k] > lo[k] && s.at[k] < hi[k]);
    for &Spot {
        axis,
        up,
        at,
        out,
        size,
    } in spots.iter().filter(close)
    {
        let ([x, y, z], [a, b, c]) = (at, out);
        let probe = |far: f32| there([x + far * a, y + far * b, z + far * c]);
        if behind.into_iter().any(probe) {
            let area = size[(axis + 1) % 3] * size[(axis + 2) % 3];
            let (all, more, normal, faces) = &mut found[axis];
            *all += area;
            let way = if up { area } else { -area };
            *more += way;
            for (normal, out) in normal.iter_mut().zip(out) {
                *normal += way * out;
            }
            faces.push((at, size));
        }
    }
    let axis = (0..3).max_by(|&a, &b| found[a].0.total_cmp(&found[b].0))?;
    let (_, up, normal, all) = std::mem::take(&mut found[axis]);
    let normal = normal.map(|v| v * 1_f32.copysign(up));
    Some(Faces { axis, normal, all })
}

/// What some faces of a piece are as one joint.
fn joint(plan: &Plan, piece: &Piece, faces: &Faces) -> Option<Joint> {
    let frame = plan.frame(piece);
    let across = [(faces.axis + 1) % 3, (faces.axis + 2) % 3];
    let area = |size: &V3| size[across[0]] * size[across[1]];
    let all: f32 = faces.all.iter().map(|f| area(&f.1)).sum();
    let long = dot(faces.normal, faces.normal).sqrt();
    if all < 1e-6 || long < 1e-9 {
        return None;
    }
    let normal = faces.normal.map(|v| v / long);
    let mut along = [0.; 3];
    along[across[0]] = 1.;
    let lean = dot(along, normal);
    let along: V3 = std::array::from_fn(|k| along[k] - lean * normal[k]);
    let long = dot(along, along).sqrt();
    let along = along.map(|v| v / long);
    let axes = [normal, along, cross(normal, along)];
    let middle: V3 =
        std::array::from_fn(|k| faces.all.iter().map(|(p, s)| p[k] * area(s)).sum::<f32>() / all);
    // Spread of the contact along each axis, then turned into moments.
    let (mut spread, mut reach) = ([0.; 3], [0.; 3]);
    for (p, size) in &faces.all {
        let off: V3 = std::array::from_fn(|k| p[k] - middle[k]);
        for (i, &k) in across.iter().enumerate() {
            let d = dot(off, axes[1 + i]);
            spread[1 + i] += area(size) * (d * d + size[k] * size[k] / 12.);
            reach[1 + i] = f32::max(reach[1 + i], d.abs() + 0.5 * size[k]);
        }
    }
    Some(Joint {
        of: [0, 0],
        lies: None,
        bond: &MORTAR,
        axes: axes.map(|v| turned(frame.turn, v)),
        center: frame.place(middle),
        area: all,
        moment: [spread[1] + spread[2], spread[2], spread[1]],
        reach,
        left: 0.,
        force: [0.; 6],
    })
}

impl Joint {
    fn with(self, of: [u16; 2], bond: &'static Bond) -> Self {
        Self {
            of,
            bond,
            left: self.area * bond.toughness,
            force: [0.; 6],
            ..self
        }
    }
}

/// Whether two seats may touch. On one lattice the `joint` between them may be so wide (mm).
pub(super) fn near(plan: &Plan, a: &Seat, b: &Seat, joint: i32) -> bool {
    if a.frame == b.frame {
        let ([p, q], [r, s]) = (a.ends(), b.ends());
        let gap = |lo: i16, hi: i16| i32::from(lo) - i32::from(hi) <= joint;
        return (0..3).all(|k| gap(p[k], s[k]) && gap(r[k], q[k]));
    }
    let half = |s: &Seat| s.size.map(|v| 0.5e-3 * f32::from(v));
    let middle = |s: &Seat| {
        let half = half(s);
        let at = std::array::from_fn(|k| f32::from(s.at[k]) * 1e-3 + half[k]);
        plan.frames[usize::from(s.frame)].place(at)
    };
    let (p, q) = (middle(a), middle(b));
    let apart: V3 = std::array::from_fn(|k| q[k] - p[k]);
    let far = |v: V3| v.iter().map(|v| v * v).sum::<f32>().sqrt();
    if far(apart) > far(half(a)) + far(half(b)) + NEAR {
        return false;
    }
    // Along each side of one, whether the other one comes that close.
    let sides = |s: &Seat| -> [V3; 3] { std::array::from_fn(|k| plan.along(s, k)) };
    let ([m, n], [g, h]) = ([sides(a), sides(b)], [half(a), half(b)]);
    let reach = |way: V3| -> f32 {
        (0..3)
            .map(|k| g[k] * dot(m[k], way).abs() + h[k] * dot(n[k], way).abs())
            .sum()
    };
    let mut ways = m.iter().chain(&n);
    ways.all(|&way| dot(apart, way).abs() < reach(way) + NEAR)
}
