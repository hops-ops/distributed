//! How weight finds its way to the ground. Every joint is a stiff spring, for
//! moving apart, sliding, bending and twisting. The pieces settle until all
//! springs together carry all the weight. Then the stress in each joint is
//! known, and in each piece that bends. What is asked for too much parts, or
//! snaps.
//!
//! A joint keeps what it passes on. After a change only what is near is out of
//! balance, and that is where the search looks at single pieces. Further away
//! they move in blocks.
use super::{find, Breaks, Cluster, Form, Joint, Piece, Plan, CELL, GROUND, MORTAR, V3};
use std::collections::HashMap;

/// Displacement and rotation of a piece, or force and moment on it.
pub(super) type Six = [f64; 6];
type Three = [f64; 3];

const GRAVITY: f32 = 9.81;
/// Stiffness against sliding, as a part of that against moving apart.
const SHEAR: f64 = 0.4;
/// Where the search for the balance ends, as a part of the weight.
const CLOSE: f64 = 1e-3;
/// What is kept for later is this much closer, or a change far away would already
/// be too much.
const CLOSER: f64 = 0.3;
/// From this strain on something breaks, whatever the rest carries: what loses its
/// hold all at once feels twice its weight.
const FAR: f64 = 2.;
/// How many joints the search for the balance looks at in one go. It takes
/// about as long for a cottage as for a wall.
const GO: usize = 120_000;
/// From some hundred pieces on those of a cube of this size (m) are one block, if
/// they hang together and are far from any change.
const GROUP: f32 = 1.2;
const MANY: usize = 500;
/// What is not this many times as long as it is thick does not bend.
const SLENDER: i16 = 4;

/// What pulls, and the search for the balance. One that takes long is spread over
/// several calls.
pub struct Load {
    /// Where to and how much a kilogram pulls (N).
    pull: V3,
    /// Whether that is all, and nothing just fell and rocks.
    still: bool,
    search: Option<Search>,
}

impl Default for Load {
    fn default() -> Self {
        Self {
            pull: [0., 0., -GRAVITY],
            still: true,
            search: None,
        }
    }
}

/// How much of what it can bear each thing is asked for. It breaks above 1.
struct Strains {
    joints: Vec<(usize, f64)>,
    /// Pieces that bend: which one, and where on its lattice along its longest
    /// side the most (m).
    pieces: Vec<(usize, f64, f32)>,
}

/// What moves as one: a piece, or a block of them where nothing changed.
struct Bodies {
    /// By piece.
    of: Vec<usize>,
    /// By piece, its own middle.
    at: Vec<V3>,
    center: Vec<V3>,
    mass: Vec<f32>,
    count: Vec<u32>,
}

impl Bodies {
    /// Single pieces `near` some places, or everywhere if there are none.
    fn new(plan: &Plan, cluster: &Cluster, near: &[V3]) -> Self {
        let at: Vec<V3> = cluster.pieces.iter().map(|p| p.center(plan)).collect();
        let n = at.len();
        let mut root: Vec<usize> = (0..n).collect();
        if !near.is_empty() && n > MANY {
            let close = |p: &V3| {
                let far = |q: &V3| (0..3).all(|k| (p[k] - q[k]).abs() < GROUP);
                near.iter().any(far)
            };
            let joints = || cluster.joints.iter().map(|j| (j, j.of.map(usize::from)));
            let cell = |p: usize| at[p].map(|v| (v / GROUP).floor() as i32);
            let mut single: Vec<_> = at.iter().map(close).collect();
            // A long piece may end there and have its middle elsewhere.
            for (joint, [a, b]) in joints() {
                if b < n && single[a] != single[b] && close(&joint.center) {
                    (single[a], single[b]) = (true, true);
                }
            }
            for (_, [a, b]) in joints() {
                if b < n && cell(a) == cell(b) && !single[a] && !single[b] {
                    let [a, b] = [a, b].map(|p| find(&mut root, p));
                    root[a.max(b)] = a.min(b);
                }
            }
        }
        let mut all = Self {
            of: Vec::with_capacity(n),
            center: Vec::new(),
            mass: Vec::new(),
            count: Vec::new(),
            at: Vec::new(),
        };
        // The root of a block is its first piece.
        for (i, (piece, at)) in cluster.pieces.iter().zip(&at).enumerate() {
            let first = find(&mut root, i);
            let body = if first == i {
                all.center.push([0.; 3]);
                all.mass.push(0.);
                all.count.push(0);
                all.mass.len() - 1
            } else {
                all.of[first]
            };
            let mass = piece.mass(plan);
            all.of.push(body);
            all.mass[body] += mass;
            all.count[body] += 1;
            for (sum, v) in all.center[body].iter_mut().zip(at) {
                *sum += mass * v;
            }
        }
        for (center, mass) in all.center.iter_mut().zip(&all.mass) {
            *center = center.map(|v| v / mass);
        }
        all.at = at;
        all
    }
}

/// Sets of bodies that hang together the most, and how each gives way as if all
/// others stood still. The first are the bodies, each in a set of its own. Every
/// next one joins each set to the one that holds it the most.
struct Level {
    /// The set of each one below, and how far from the middle of that it is.
    of: Vec<usize>,
    arm: Vec<Three>,
    own: Vec<[Six; 6]>,
}

impl Level {
    /// All of them, until nothing is left to join.
    fn all(cluster: &Cluster, bodies: &Bodies, springs: &[Spring]) -> Vec<Self> {
        let mut center = bodies.center.clone();
        let mut springs = springs.to_vec();
        let mut levels = vec![Self {
            of: Vec::new(),
            arm: Vec::new(),
            own: alone(&springs, center.len()),
        }];
        loop {
            let n = center.len();
            let mut most = vec![(0., n); n];
            for spring in springs.iter().filter(|s| s.of.iter().all(|&b| b < n)) {
                let [a, b] = spring.of;
                for (a, b) in [(a, b), (b, a)] {
                    if spring.push > most[a].0 {
                        most[a] = (spring.push, b);
                    }
                }
            }
            let mut root: Vec<usize> = (0..n).collect();
            for (a, &(_, b)) in most.iter().enumerate().filter(|(_, m)| m.1 < n) {
                let [a, b] = [a, b].map(|p| find(&mut root, p));
                root[a.max(b)] = a.min(b);
            }
            // The middle of a set is that of its first one.
            let (mut of, mut above) = (Vec::with_capacity(n), Vec::new());
            for (i, at) in center.iter().enumerate() {
                let first = find(&mut root, i);
                if first == i {
                    above.push(*at);
                    of.push(above.len() - 1);
                } else {
                    of.push(of[first]);
                }
            }
            if above.len() == n {
                return levels;
            }
            for spring in &mut springs {
                spring.of = spring.of.map(|b| of.get(b).copied().unwrap_or(usize::MAX));
                spring.arm = arms(&cluster.joints[spring.joint], spring.of, &above);
            }
            springs.retain(|s| s.of[0] != s.of[1]);
            let arm = of.iter().zip(&center);
            let arm = arm.map(|(&g, at)| std::array::from_fn(|k| f64::from(at[k] - above[g][k])));
            levels.push(Self {
                arm: arm.collect(),
                of,
                own: alone(&springs, above.len()),
            });
            center = above;
        }
    }

    /// Add how each set would move alone under these forces, and all above it.
    fn add(levels: &[Self], rest: &[Six], out: &mut [Six]) {
        for ((out, own), rest) in out.iter_mut().zip(&levels[0].own).zip(rest) {
            let [a, b, c, d, e, f] = own;
            let [a, b, c] = [times(a, rest), times(b, rest), times(c, rest)];
            let [d, e, f] = [times(d, rest), times(e, rest), times(f, rest)];
            *out = plus(out, 1., &[a, b, c, d, e, f]);
        }
        if let Some(above) = levels.get(1) {
            let mut sum = vec![[0.; 6]; above.own.len()];
            gather(&above.of, &above.arm, rest, &mut sum);
            let mut moved = vec![[0.; 6]; sum.len()];
            Self::add(&levels[1..], &sum, &mut moved);
            spread(&above.of, &above.arm, &moved, out);
        }
    }
}

/// How each of some bodies gives way as if everything else stood still.
fn alone(springs: &[Spring], bodies: usize) -> Vec<[Six; 6]> {
    let mut own = vec![[[0.; 6]; 6]; bodies];
    for spring in springs {
        for (&body, arm) in spring.of.iter().zip(spring.arm) {
            if let Some(own) = own.get_mut(body) {
                spring.hold(arm, own);
            }
        }
    }
    own.into_iter().map(inverse).collect()
}

/// Forces on some things, felt by the sets that they are in.
fn gather(of: &[usize], arm: &[Three], rest: &[Six], out: &mut [Six]) {
    for ((&g, arm), &[a, b, c, d, e, f]) in of.iter().zip(arm).zip(rest) {
        let [x, y, z] = cross(*arm, [a, b, c]);
        out[g] = plus(&out[g], 1., &[a, b, c, d + x, e + y, f + z]);
    }
}

/// How things move with the sets that they are in.
fn spread(of: &[usize], arm: &[Three], moved: &[Six], out: &mut [Six]) {
    for ((&g, arm), out) in of.iter().zip(arm).zip(out) {
        let [a, b, c, d, e, f] = moved[g];
        let [x, y, z] = cross([d, e, f], *arm);
        *out = plus(out, 1., &[a + x, b + y, c + z, d, e, f]);
    }
}

/// Conjugate gradients, led by how each body gives way alone, and larger and
/// larger sets of them. Without those, weight that has far to go would take a step
/// for each piece on its way.
struct Search {
    /// What it is for.
    pieces: Vec<Piece>,
    joints: Vec<[u16; 2]>,
    near: Vec<V3>,
    bodies: Bodies,
    springs: Vec<Spring>,
    levels: Vec<Level>,
    /// How the bodies moved since it began, and what is out of balance.
    x: Vec<Six>,
    rest: Vec<Six>,
    way: Vec<Six>,
    size: f64,
    /// How large the rest may be at the end.
    enough: f64,
}

#[derive(Clone, Copy)]
struct Spring {
    /// Which of the joints, and what that passed on when the search began.
    joint: usize,
    force: Six,
    /// Bodies. One that is not there is the ground.
    of: [usize; 2],
    /// From the centre of each to the joint.
    arm: [Three; 2],
    /// Straight across it, and how stiff it is that way and along itself.
    across: Three,
    push: f64,
    slide: f64,
    turn: [Three; 3],
}

fn cross([a, b, c]: Three, [x, y, z]: Three) -> Three {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn along(a: Three, b: Three) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn times(a: &Six, b: &Six) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3] + a[4] * b[4] + a[5] * b[5]
}

fn dot(a: &[Six], b: &[Six]) -> f64 {
    a.iter().zip(b).map(|(a, b)| times(a, b)).sum()
}

/// The first and some of the second. Searches spend their time here and in what is
/// above, so there is no loop in it: one is slow where coverage is measured.
fn plus(a: &Six, part: f64, b: &Six) -> Six {
    [
        a[0] + part * b[0],
        a[1] + part * b[1],
        a[2] + part * b[2],
        a[3] + part * b[3],
        a[4] + part * b[4],
        a[5] + part * b[5],
    ]
}

/// The two halves of a [`Six`].
fn halves([a, b, c, d, e, f]: Six) -> [Three; 2] {
    [[a, b, c], [d, e, f]]
}

/// From the centre of each of two bodies to a joint between them.
fn arms(joint: &Joint, of: [usize; 2], centers: &[V3]) -> [Three; 2] {
    of.map(|p| {
        centers.get(p).map_or([0.; 3], |c| {
            std::array::from_fn(|k| f64::from(joint.center[k] - c[k]))
        })
    })
}

/// Gauss and Jordan. What nothing holds does not move.
fn inverse(mut a: [Six; 6]) -> [Six; 6] {
    let mut out: [Six; 6] = std::array::from_fn(|i| std::array::from_fn(|k| f64::from(i == k)));
    let least: Six = std::array::from_fn(|i| 1e-9 * a[i][i] + 1e-12);
    for i in 0..6 {
        let one = a[i][i].max(least[i]).recip();
        for row in [&mut a[i], &mut out[i]] {
            row.iter_mut().for_each(|v| *v *= one);
        }
        let (from, to) = (a[i], out[i]);
        for j in (0..6).filter(|&j| j != i) {
            let part = a[j][i];
            for k in 0..6 {
                a[j][k] -= part * from[k];
                out[j][k] -= part * to[k];
            }
        }
    }
    out
}

impl Spring {
    fn new(place: usize, joint: &Joint, of: [usize; 2], centers: &[V3]) -> Self {
        let arm = arms(joint, of, centers);
        let axes = joint.axes.map(|a| a.map(f64::from));
        let apart: Three = std::array::from_fn(|k| arm[0][k] - arm[1][k]);
        let long = along(apart, axes[0]).abs().max(0.02) / f64::from(joint.bond.stiff);
        let push = f64::from(joint.area) / long;
        let [twist, u, v] = joint.moment.map(|m| f64::from(m) / long);
        let stiff = [SHEAR * twist, u, v];
        Self {
            joint: place,
            force: joint.force,
            of,
            arm,
            across: axes[0],
            push,
            slide: SHEAR * push,
            turn: std::array::from_fn(|i| {
                std::array::from_fn(|j| (0..3).map(|k| stiff[k] * axes[k][i] * axes[k][j]).sum())
            }),
        }
    }

    /// Force and moment that the second body feels less than the first, at
    /// the joint, where both move like this.
    fn pull(&self, x: &[Six]) -> Six {
        let end = |i: usize| {
            x.get(self.of[i]).map_or([0.; 6], |&[a, b, c, d, e, f]| {
                let [x, y, z] = cross([d, e, f], self.arm[i]);
                [a + x, b + y, c + z, d, e, f]
            })
        };
        let [moved, turn] = halves(plus(&end(1), -1., &end(0)));
        let more = (self.push - self.slide) * along(moved, self.across);
        let [u, v, w] = self.turn;
        [
            self.slide * moved[0] + more * self.across[0],
            self.slide * moved[1] + more * self.across[1],
            self.slide * moved[2] + more * self.across[2],
            along(u, turn),
            along(v, turn),
            along(w, turn),
        ]
    }

    /// Add what a body feels at the end of this arm when it moves along each axis,
    /// and when it turns about each.
    fn hold(&self, arm: Three, own: &mut [Six; 6]) {
        for k in 0..3 {
            let unit: Three = std::array::from_fn(|i| f64::from(i == k));
            let turns = [[0.; 3], self.turn[k]];
            for (i, moved) in [unit, cross(unit, arm)].into_iter().enumerate() {
                let more = (self.push - self.slide) * along(moved, self.across);
                let force = std::array::from_fn(|k| self.slide * moved[k] + more * self.across[k]);
                let turn = cross(arm, force);
                let out = &mut own[3 * i + k];
                for k in 0..3 {
                    out[k] += force[k];
                    out[3 + k] += turn[k] + turns[i][k];
                }
            }
        }
    }

    fn add(&self, pull: Six, out: &mut [Six]) {
        let [a, b, c, d, e, f] = pull;
        for (i, sign) in [(0, -1.), (1, 1.)] {
            if let Some(out) = out.get_mut(self.of[i]) {
                let [x, y, z] = cross(self.arm[i], [a, b, c]);
                *out = plus(out, sign, &[a, b, c, d + x, e + y, f + z]);
            }
        }
    }
}

/// How much of what it can bear a joint is asked for.
fn strain(joint: &Joint, still: bool) -> f64 {
    let area = f64::from(joint.area);
    let [_, u, v] = joint.reach.map(f64::from);
    let of = joint.moment.map(f64::from);
    // Force and moment along its own axes.
    let axes = joint.axes.map(|a| a.map(f64::from));
    let [force, moment] = halves(joint.force).map(|v| axes.map(|a| along(v, a)));
    let pressure = -force[0] / area;
    let bent = moment[1].abs() * v / of[1] + moment[2].abs() * u / of[2];
    let slide = force[1].hypot(force[2]) / area + moment[0].abs() * u.hypot(v) / of[0];
    let bond = joint.bond;
    let hold = f64::from(bond.cohesion) + f64::from(bond.friction) * pressure.max(0.);
    // Weight holds a joint shut that is cracked on one side, until it would tip
    // over its edge. Not where it rocks.
    let tips = if still && pressure > 0. {
        bent / (f64::from(bond.tension) + 3. * pressure)
    } else {
        (bent - pressure) / f64::from(bond.tension)
    };
    tips.max((bent + pressure) / f64::from(bond.crush))
        .max(slide / hold)
}

/// What a piece feels somewhere, spread over some of its length.
struct Hold {
    at: V3,
    /// How far it reaches along the piece to either side (m).
    half: f64,
    force: Three,
    moment: Three,
}

/// Stress in a piece that is held like this, as a part of what snaps it, and
/// where on its lattice along its longest side that is the highest (m).
fn bend(plan: &Plan, piece: &Piece, holds: &[Hold]) -> (f64, f32) {
    let (seat, frame) = (piece.seat(plan), plan.frame(piece));
    let long = seat.long();
    let across = [(long + 1) % 3, (long + 2) % 3];
    let axis = |k: usize| plan.along(seat, k).map(f64::from);
    let (way, sides) = (axis(long), across.map(axis));
    let middle = frame.place(seat.point(seat.grid.map(|n| 0.5 * f32::from(n))));
    let cell = seat.cell().map(f64::from);
    let half = 0.5 * cell[long] * f64::from(seat.grid[long]);
    // An open section is as much weaker as it is lighter.
    let part = match seat.form {
        Form::Rolled(_) => seat.form.fills(),
        _ => 1.,
    };
    let bends = f64::from(seat.material.traits().bends * part);
    if piece.cells.count() == seat.volume() {
        // Most carry far less than would matter, wherever that is.
        let [a, b] = across.map(|k| cell[k] * f64::from(seat.grid[k]));
        let far = |v: Three| along(v, v).sqrt();
        let holds = holds.iter();
        let most = holds.map(|h| far(h.moment) + 2. * half * far(h.force));
        if 6. * most.sum::<f64>() < 0.5 * bends * a * b * a.min(b) {
            return (0., 0.);
        }
    }
    // Which voxels are left in each slice.
    let mut slices = vec![Vec::new(); usize::from(seat.grid[long])];
    for i in piece.cells.iter() {
        let v = seat.voxel(i);
        slices[usize::from(v[long])].push(across.map(|k| {
            let off = f64::from(v[k]) + 0.5 - 0.5 * f64::from(seat.grid[k]);
            off * cell[k]
        }));
    }
    // A stump of one slice cannot snap.
    if slices.iter().filter(|s| !s.is_empty()).count() < 2 {
        return (0., 0.);
    }
    let mut most = (0., 0.);
    for (i, slice) in slices.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        let on = (i as f64 + 0.5) * cell[long] - half;
        // All that holds the piece on one side of the slice.
        let (mut pull, mut moment) = (0., [0.; 3]);
        for hold in holds {
            let off: Three = std::array::from_fn(|k| f64::from(hold.at[k] - middle[k]));
            let at = along(off, way);
            let h = hold.half.max(1e-3);
            let to = on - at;
            let end = to.min(h);
            if end <= -h {
                continue;
            }
            // Even for the force, and rising evenly for the moment.
            let part = (end + h) / (2. * h);
            let even = ((end * end - h * h) / 2. - to * (end + h)) / (2. * h);
            let rise = (end.powi(3) + h.powi(3)) / 3. - to * (end * end - h * h) / 2.;
            let rise = 1.5 * rise / h.powi(3);
            let beside = cross(std::array::from_fn(|k| off[k] - at * way[k]), hold.force);
            let lever = cross(way, hold.force);
            pull += part * along(hold.force, way);
            for k in 0..3 {
                moment[k] += even * lever[k] + rise * hold.moment[k] + part * beside[k];
            }
        }
        let count = slice.len() as f64;
        let area = count * cell[across[0]] * cell[across[1]];
        let mut stress = (-pull).max(0.) / area;
        for (side, other) in [(0, 1), (1, 0)] {
            // It bends about one side, and is as strong as it is deep.
            let deep = cell[across[other]];
            let mean = slice.iter().map(|p| p[other]).sum::<f64>() / count;
            let spread = slice.iter().map(|p| (p[other] - mean).powi(2)).sum::<f64>();
            let far = slice.iter().map(|p| (p[other] - mean).abs());
            let far = far.fold(0., f64::max) + 0.5 * deep;
            let moment_of_area = area / count * (spread + count * deep * deep / 12.);
            stress += along(moment, sides[side]).abs() * far / moment_of_area;
        }
        if stress > most.0 {
            most = (stress, on);
        }
    }
    (
        most.0 / bends,
        seat.point([0.; 3])[long] + (most.1 + half) as f32,
    )
}

impl Search {
    fn new(plan: &Plan, cluster: &Cluster, near: &[V3], pull: V3) -> Self {
        let bodies = Bodies::new(plan, cluster, near);
        let of = |p: u16| bodies.of.get(usize::from(p)).copied().unwrap_or(usize::MAX);
        let joints = cluster.joints.iter().enumerate();
        let joints = joints.map(|(i, j)| (i, j, j.of.map(of)));
        let springs: Vec<_> = joints
            .filter(|(_, _, [a, b])| a != b)
            .map(|(i, joint, of)| Spring::new(i, joint, of, &bodies.center))
            .collect();
        let [x, y, z] = pull.map(f64::from);
        let weigh = |&m: &f32| [x, y, z, 0., 0., 0.].map(|v| v * f64::from(m));
        let mut rest: Vec<Six> = bodies.mass.iter().map(weigh).collect();
        for spring in &springs {
            spring.add(spring.force.map(|v| -v), &mut rest);
        }
        let weight: f64 = cluster
            .pieces
            .iter()
            .map(|p| f64::from(p.mass(plan)).powi(2))
            .sum();
        let mut new = Self {
            pieces: cluster.pieces.clone(),
            joints: cluster.joints.iter().map(|j| j.of).collect(),
            near: near.to_vec(),
            levels: Level::all(cluster, &bodies, &springs),
            bodies,
            springs,
            x: vec![[0.; 6]; rest.len()],
            rest,
            way: Vec::new(),
            size: 0.,
            enough: weight * (x * x + y * y + z * z) * CLOSE * CLOSE,
        };
        new.way = new.led();
        new.size = dot(&new.rest, &new.way);
        new
    }

    /// Whether it is still about the same thing.
    fn is_for(&self, cluster: &Cluster, near: &[V3]) -> bool {
        self.pieces == cluster.pieces
            && self.near == near
            && self.joints.iter().eq(cluster.joints.iter().map(|j| &j.of))
    }

    /// About where what is out of balance would move everything.
    fn led(&self) -> Vec<Six> {
        let mut out = vec![[0.; 6]; self.rest.len()];
        Level::add(&self.levels, &self.rest, &mut out);
        out
    }

    /// Search on until so little is left, and look at so many joints at most.
    fn go(&mut self, joints: usize, close: f64) {
        for _ in 0..joints / self.springs.len().max(400) {
            if self.left() <= close {
                return;
            }
            let mut held = vec![[0.; 6]; self.way.len()];
            for spring in &self.springs {
                spring.add(spring.pull(&self.way), &mut held);
            }
            let step = self.size / dot(&self.way, &held);
            for (x, way) in self.x.iter_mut().zip(&self.way) {
                *x = plus(x, step, way);
            }
            for (rest, held) in self.rest.iter_mut().zip(&held) {
                *rest = plus(rest, -step, held);
            }
            let z = self.led();
            let next = dot(&self.rest, &z);
            for (way, z) in self.way.iter_mut().zip(&z) {
                *way = plus(z, next / self.size, way);
            }
            self.size = next;
        }
    }

    /// How far from the balance it is. At 1 it is there.
    fn left(&self) -> f64 {
        // Nothing may be left that weighs anything.
        (dot(&self.rest, &self.rest) / self.enough.max(1e-12)).sqrt()
    }

    /// Tell the joints what they pass on now.
    fn tell(&self, joints: &mut [Joint]) {
        for spring in &self.springs {
            let pull = spring.pull(&self.x);
            let force = &mut joints[spring.joint].force;
            *force = std::array::from_fn(|k| spring.force[k] + pull[k]);
        }
    }

    /// Whether a piece is on its own.
    fn single(&self, piece: usize) -> bool {
        self.bodies.count[self.bodies.of[piece]] == 1
    }

    fn strains(&self, plan: &Plan, cluster: &Cluster, pull: V3, still: bool) -> Strains {
        let slim = |piece: &Piece| {
            let seat = piece.seat(plan);
            let least = seat.size.into_iter().min().unwrap_or(1);
            // A thin board gives, and leaves the weight to what it is nailed to.
            let gives = match seat.breaks() {
                Breaks::Tears => true,
                // A sheet bends out of the way, a beam does not.
                Breaks::Folds => seat.gives(),
                Breaks::Splinters | Breaks::Crumbles | Breaks::Flakes => seat.is_board(),
                Breaks::Chunks | Breaks::Shatters => false,
            };
            !gives && seat.size[seat.long()] >= SLENDER * least
        };
        // What holds each piece that may bend.
        let mut holds: HashMap<usize, Vec<Hold>> = HashMap::new();
        for (place, piece) in cluster.pieces.iter().enumerate() {
            if self.single(place) && slim(piece) {
                let long = piece.seat(plan).long();
                let [lo, hi] = piece.bounds(plan);
                let mass = f64::from(piece.mass(plan));
                let own = Hold {
                    at: self.bodies.at[place],
                    half: 0.5 * f64::from(hi[long] - lo[long]),
                    force: pull.map(|v| f64::from(v) * mass),
                    moment: [0.; 3],
                };
                holds.insert(place, vec![own]);
            }
        }
        let mut joints = Vec::with_capacity(self.springs.len());
        for spring in &self.springs {
            let joint = &cluster.joints[spring.joint];
            joints.push((spring.joint, strain(joint, still)));
            for (&place, sign) in joint.of.iter().zip([1., -1.]) {
                let place = usize::from(place);
                if let Some(holds) = holds.get_mut(&place) {
                    let seat = cluster.pieces[place].seat(plan);
                    let way = plan.along(seat, seat.long());
                    let reach = |k: usize| joint.reach[k] * super::dot(joint.axes[k], way).abs();
                    let [force, moment] = halves(joint.force.map(|v| sign * v));
                    holds.push(Hold {
                        at: joint.center,
                        half: f64::from(reach(1).max(reach(2))),
                        force,
                        moment,
                    });
                }
            }
        }
        let mut pieces: Vec<_> = holds
            .into_iter()
            .map(|(place, holds)| {
                let (strain, at) = bend(plan, &cluster.pieces[place], &holds);
                (place, strain, at)
            })
            .collect();
        pieces.sort_unstable_by_key(|p| p.0);
        Strains { joints, pieces }
    }
}

impl Load {
    /// Search on for the balance of a cluster, until so little is left of it, with
    /// single pieces near some places, or everywhere if there are none.
    fn search(&mut self, plan: &Plan, cluster: &Cluster, near: &[V3], close: f64) -> &Search {
        // As long as nothing changed, the search goes on.
        let same = self.search.take().filter(|s| s.is_for(cluster, near));
        // To begin a new one takes as long as a few rounds of it.
        let left = same
            .as_ref()
            .map_or(GO.saturating_sub(5 * cluster.joints.len()), |_| GO);
        let search = same.unwrap_or_else(|| Search::new(plan, cluster, near, self.pull));
        let search = self.search.insert(search);
        search.go(left, close);
        search
    }

    /// Search on for the balance of a cluster that nobody touched, and tell whether
    /// it is found. Its joints keep it, so that a blow only changes what is near.
    /// Nothing breaks.
    pub fn settle(&mut self, plan: &Plan, cluster: &mut Cluster) -> bool {
        let search = self.search(plan, cluster, &[], CLOSER);
        search.tell(&mut cluster.joints);
        search.left() <= CLOSER
    }

    /// Whether a cluster bears all that weighs on it, once that is known: then it has found
    /// its balance. Nothing breaks.
    pub fn bears(&mut self, plan: &Plan, cluster: &mut Cluster) -> Option<bool> {
        if !self.settle(plan, cluster) {
            return None;
        }
        let search = self.search.as_ref()?;
        let Strains { joints, pieces } = search.strains(plan, cluster, self.pull, self.still);
        let mut all = joints.iter().map(|j| j.1).chain(pieces.iter().map(|p| p.1));
        cluster.shaken.clear();
        Some(all.all(|strain| strain <= 1.))
    }

    /// How much of what it can bear each joint of a standing cluster carries.
    /// Nothing as long as the balance is not found: then ask again.
    pub fn strains(&mut self, plan: &Plan, cluster: &Cluster) -> Option<Vec<f64>> {
        let (pull, still) = (self.pull, self.still);
        let search = self.search(plan, cluster, &[], 1.);
        (search.left() <= 1.).then(|| {
            let mut cluster = cluster.clone();
            search.tell(&mut cluster.joints);
            let strains = search.strains(plan, &cluster, pull, still);
            strains.joints.into_iter().map(|j| j.1).collect()
        })
    }

    /// Break what carries the most of what is too much near where the cluster was
    /// [`Cluster::shaken`], or anywhere if it was not, and tell how many joints
    /// and pieces that were. The others may do once these are gone, or not: ask
    /// again until it is none. Nothing is known as long as the balance is not
    /// found.
    pub fn part(&mut self, plan: &Plan, cluster: &mut Cluster) -> Option<usize> {
        let (pull, still) = (self.pull, self.still);
        let search = self.search(plan, cluster, &cluster.shaken, 1.);
        search.tell(&mut cluster.joints);
        // Until then, what seems too much may be nothing.
        if search.left() > 1. {
            return None;
        }
        let mut strains = search.strains(plan, cluster, pull, still);
        // At the edge of a block it is only a guess.
        let mut guessed = Vec::new();
        strains.joints.retain(|&(i, strain)| {
            let Joint { of, center, .. } = cluster.joints[i];
            let pieces = of.into_iter().filter(|&p| p != GROUND);
            let known = pieces.map(usize::from).all(|p| search.single(p));
            if !known && strain > 1. {
                guessed.push(center);
            }
            known
        });
        let near = std::mem::take(&mut cluster.shaken);
        let broken = cluster.yields(plan, &strains);
        if broken > 0 {
            return Some(broken);
        }
        if guessed.is_empty() {
            return Some(0);
        }
        cluster.shaken = near;
        guessed.into_iter().for_each(|at| cluster.shake(at));
        None
    }
}

impl Cluster {
    /// Remember that something changed at a place.
    pub(super) fn shake(&mut self, at: V3) {
        let close = |p: &V3| (0..3).all(|k| (p[k] - at[k]).abs() < 0.3 * GROUP);
        if !self.shaken.iter().any(close) {
            self.shaken.push(at);
        }
    }

    /// Break what is asked for the most of what is too much, and tell how much that
    /// is. What is asked for [`FAR`] too much breaks in any case.
    fn yields(&mut self, plan: &Plan, strains: &Strains) -> usize {
        let all = strains.joints.iter().map(|j| j.1);
        let worst = all
            .chain(strains.pieces.iter().map(|p| p.1))
            .fold(1., f64::max);
        let gives = |strain: f64| strain > 1. && strain >= FAR.min(0.7 * worst);
        let mut broken = 0;
        // The last ones first, so that the others keep their places.
        for &(joint, _) in strains.joints.iter().rev().filter(|j| gives(j.1)) {
            self.part(joint);
            broken += 1;
        }
        let snaps = strains.pieces.iter().filter(|p| gives(p.1));
        let snaps: Vec<_> = snaps.map(|&(place, _, at)| (place, at)).collect();
        if !snaps.is_empty() {
            broken += snaps.len();
            self.snap(plan, &snaps);
        }
        broken
    }

    /// Break what a loose cluster cannot bear where it lies on some points, each
    /// of one of its pieces, and tell whether anything did. All is as it was
    /// built, and so is `pull`, the force on each kilogram (N).
    pub fn lie(&mut self, plan: &Plan, on: &[(u16, V3)], pull: V3) -> bool {
        let own = self.joints.len();
        // It lay another way before.
        self.joints.iter_mut().for_each(|j| j.force = [0.; 6]);
        // Straight against what pulls.
        let far = super::dot(pull, pull).sqrt().max(1e-6);
        let up = pull.map(|v| v / far);
        let least = (0..3).min_by(|&a, &b| up[a].abs().total_cmp(&up[b].abs()));
        let mut side = [0.; 3];
        side[least.unwrap_or(0)] = 1.;
        let along = super::cross(up, side);
        let long = super::dot(along, along).sqrt();
        let along = along.map(|v| v / long);
        let area = 4. * CELL * CELL;
        self.joints.extend(on.iter().map(|&(piece, center)| Joint {
            of: [piece, GROUND],
            lies: None,
            bond: &MORTAR,
            axes: [up, along, super::cross(up, along)],
            center,
            area,
            moment: [area * area / 6.; 3],
            reach: [0., CELL, CELL],
            left: 0.,
            force: [0.; 6],
        }));
        let near: Vec<_> = on.iter().map(|p| p.1).collect();
        let mut search = Search::new(plan, self, &near, pull);
        search.go(GO, 1.);
        search.tell(&mut self.joints);
        let mut strains = search.strains(plan, self, pull, false);
        self.joints.truncate(own);
        strains.joints.retain(|j| j.0 < own);
        // It fell, so what is about right will do.
        search.left() <= 10. && self.yields(plan, &strains) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Building, Frame};
    use super::*;

    #[test]
    fn a_joint_beside_the_middle_of_two_pieces_moves_and_turns_both() {
        let joint = Spring {
            joint: 0,
            force: [0.; 6],
            of: [0, 1],
            arm: [[1., 2., -1.], [-2., 1., 1.]],
            across: [1., 0., 0.],
            push: 2.,
            slide: 3.,
            turn: [[5., 0., 0.], [0., 6., 0.], [0., 0., 7.]],
        };
        // Its ends move by (0, 5, 8) and (-1, -2, 10).
        let x = [[1., 2., 3., 2., -1., 1.], [-2., 1., 5., -1., 3., 2.]];
        let pull = joint.pull(&x);
        assert_eq!(pull, [-2., -21., 6., -15., 24., 7.]);
        let mut held = [[0.; 6]; 2];
        joint.add(pull, &mut held);
        let [a, b] = held;
        assert_eq!(a, [2., 21., -6., 24., -20., 10.]);
        assert_eq!(b, [-2., -21., 6., 12., 34., 51.]);
    }

    /// Something small weighs next to nothing beside a whole building. The search
    /// must not end before it has found that too.
    #[test]
    fn the_search_ends_at_the_balance() {
        for what in Building::ALL {
            let plan = what.plan(5, Frame::level([0.; 3]));
            let mut all = plan.built();
            // What nothing holds has no balance, and the search would go on for ever.
            assert!(all.shed(true).is_empty(), "{what:?}");
            let load = Load::default();
            let mut search = Search::new(&plan, &all, &[], load.pull);
            let [found, exact] = [1., 1e-3].map(|close| {
                while search.left() > close {
                    search.go(GO, close);
                }
                search.tell(&mut all.joints);
                search.strains(&plan, &all, load.pull, load.still)
            });
            let joints = found.joints.iter().zip(&exact.joints);
            let off = joints.map(|(a, b)| (a.1 - b.1).abs()).fold(0., f64::max);
            assert!(off < 0.05, "{what:?}: {off}");
            // And no beam or slab of it snaps when somebody knocks at it.
            let bent = exact.pieces.iter().map(|p| p.1).fold(0., f64::max);
            assert!(bent < 0.95, "{what:?}: {bent}");
        }
    }
}
