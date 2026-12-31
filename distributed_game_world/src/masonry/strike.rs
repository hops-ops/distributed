//! What a blow does. Some of its work goes into what holds the piece that it
//! lands on. The rest goes into the piece, which comes apart in the way of its
//! material.
use super::{contact, roll, Breaks, Cells, Cluster, Form, Joint, Piece, Plan, Seat, GROUND, V3};
use std::collections::BTreeMap;

/// Something that hits.
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    /// Where, on the cluster as it was built.
    pub at: V3,
    /// Work that goes into breaking (J).
    pub work: f32,
}

/// How far a blow is felt in the joints (m), and how much of their area (m²)
/// makes them take their part of it.
const FELT: f32 = 0.24;
const FIRM: f32 = 0.01;
/// What is smaller than this is gravel (m³).
const GRAVEL: f32 = 0.3e-3;
/// How much more work it takes to chip stone than to open a crack as large.
const CHIP: f32 = 8.;
/// How far apart the fibres of a timber break, as a part of how thick it is, and
/// how uneven a crack through a stone is, in voxels.
const JAGGED: f32 = 1.4;
const UNEVEN: f32 = 0.35;
/// How far a piece has to be shoved until what weighs on it drops, as a part of
/// how far it reaches below that.
const SHOVE: f32 = 0.06;
/// A stone rings, and does not crack, below so many times the work that opens a
/// crack through all of it.
const RINGS: f32 = 2.;
/// The same for a joint and all of a blow that goes into the joints there, as a part of
/// the work that would part it now. Pellets do not shift a drum of half a ton, however
/// many hit it.
const STIRS: f32 = 0.25;
/// About how wide a plate of old plaster is (m), and the work that takes it off
/// its laths (J/m²).
const PLATE: f32 = 0.24;
const LOOSE: f32 = 100.;
/// Work that surely cracks a sheet (J), and voxels that are too few for that.
const CRACKS: f32 = 150.;
const SHEET: usize = 24;
/// How deep something that does 1 J/m² to a stone goes into it (m).
const CRATER: f32 = 0.01;
/// Nothing is closer than this to what goes off (m).
const CLOSEST: f32 = 0.3;

impl Breaks {
    /// Which part of a blow goes into a piece that is held firmly.
    const fn takes(self) -> f32 {
        match self {
            Self::Chunks => 0.3,
            Self::Splinters => 0.45,
            Self::Crumbles | Self::Flakes => 0.85,
            Self::Shatters => 1.,
            Self::Tears | Self::Folds => 0.5,
        }
    }

    /// How deep a blow goes, however strong it is (m).
    const fn bite(self) -> f32 {
        match self {
            Self::Chunks => 0.02,
            Self::Splinters | Self::Flakes => 0.03,
            Self::Crumbles => 0.1,
            Self::Tears | Self::Folds | Self::Shatters => 0.15,
        }
    }
}

/// Less than this many voxels of something is gravel. Halves of something small
/// are not, nor is a shard of glass that is seen.
pub(super) fn gravel(seat: &Seat) -> usize {
    if seat.breaks() == Breaks::Shatters {
        return 3;
    }
    let one: f32 = seat.cell().iter().product();
    ((GRAVEL / one).ceil() as usize)
        .min(seat.volume() / 4)
        .max(1)
}

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

impl Joint {
    /// The place in it that is the closest to another one.
    fn nearest(&self, to: V3) -> V3 {
        let off: V3 = std::array::from_fn(|k| to[k] - self.center[k]);
        (1..3).fold(self.center, |at, k| {
            let (axis, reach) = (self.axes[k], self.reach[k]);
            let on = super::dot(off, axis).clamp(-reach, reach);
            std::array::from_fn(|i| at[i] + on * axis[i])
        })
    }

    /// How much of its area (m²) feels a blow.
    fn feels(&self, at: V3) -> f32 {
        let off: V3 = std::array::from_fn(|k| at[k] - self.center[k]);
        // What the contact does not reach of the way there.
        let mut left = [0.; 3];
        let mut close = self.area;
        for (k, left) in left.iter_mut().enumerate() {
            let on = super::dot(off, self.axes[k]);
            let reach = if k > 0 { self.reach[k] } else { 0. };
            *left = on - on.clamp(-reach, reach);
            if reach > FELT {
                close *= FELT / reach;
            }
        }
        close * (-(apart(left, [0.; 3]) / FELT).powi(2)).exp()
    }

    /// The work that would part it now. What weighs on it holds it as well: blow by blow
    /// that has to be shoved aside against its friction.
    fn holds(&self) -> f32 {
        let [x, y, z, ..] = self.force.map(|v| v as f32);
        let weight = (-super::dot([x, y, z], self.axes[0])).max(0.);
        let way = SHOVE * self.reach[1].min(self.reach[2]);
        self.left + way * self.bond.friction * weight
    }

    /// Take its share of a blow, and tell whether it parts.
    fn gives(&mut self, work: f32, blow: f32) -> bool {
        let holds = self.holds();
        if blow < STIRS * holds {
            return false;
        }
        self.left -= work;
        work >= holds
    }
}

impl Cluster {
    /// The piece that has the voxel closest to a point, no further than `far`.
    pub fn piece_at(&self, plan: &Plan, point: V3, far: f32) -> Option<usize> {
        closest(plan, &self.near(plan, point, far), point, far).map(|(place, _)| place)
    }

    /// The pieces with their seat no further than `far` from a point, by their
    /// places. To look for several around there takes only one search through a
    /// whole building.
    pub fn near(&self, plan: &Plan, point: V3, far: f32) -> Vec<(usize, Piece)> {
        let near = |(_, p): &(usize, Piece)| away(p.seat(plan), plan.frame(p).find(point)) <= far;
        let pieces = self.pieces.iter().copied().enumerate();
        pieces.filter(near).collect()
    }

    /// Hit the piece at a place. Ask [`Cluster::shed`] afterwards what is
    /// held by nothing now.
    pub fn strike(&mut self, plan: &Plan, place: usize, blow: Blow, key: u32) {
        let piece = self.pieces[place];
        let takes = piece.seat(plan).breaks().takes();
        let takes = self.loosen(blow, takes);
        let own = Blow {
            work: blow.work * takes,
            ..blow
        };
        let deep = piece.seat(plan).breaks().bite();
        let parts = crack(plan, piece, own, deep, key);
        if parts != [piece] {
            self.shake(blow.at);
            self.leave(plan, vec![(place, parts)]);
        }
    }

    /// It falls on something with one of its pieces. That is blunt: it cuts no
    /// steel, which bends, but it tears bolts.
    pub fn fall(&mut self, plan: &Plan, place: usize, blow: Blow, key: u32) {
        if self.pieces[place].seat(plan).breaks() == Breaks::Folds {
            self.loosen(blow, 0.);
        } else {
            self.strike(plan, place, blow, key);
        }
    }

    /// The joints take their share of a blow. Tell what is left for the piece that
    /// it lands on, which `takes` so much of it: far from all joints everything.
    fn loosen(&mut self, blow: Blow, takes: f32) -> f32 {
        let feels: Vec<f32> = self.joints.iter().map(|j| j.feels(blow.at)).collect();
        let all = feels.iter().sum::<f32>() + FIRM;
        let takes = 1. - (1. - takes) * (1. - FIRM / all);
        let blow = blow.work * (1. - takes);
        for i in (0..self.joints.len()).rev() {
            let work = blow * feels[i] / (all - FIRM).max(1e-9);
            if self.joints[i].gives(work, blow) {
                self.part(i);
            }
        }
        takes
    }

    /// Something goes off at a place. Its pressure goes into all joints and pieces
    /// around, less of it further away: `work` is what it does on a square metre
    /// one metre away. A place in the `shade` of others is so much further away. Ask
    /// [`Cluster::shed`] afterwards.
    pub fn blast(&mut self, plan: &Plan, blow: Blow, shade: impl Fn(V3) -> f32, key: u32) {
        let does = |far: f32| blow.work / far.max(CLOSEST).powi(2);
        for i in (0..self.joints.len()).rev() {
            let joint = &mut self.joints[i];
            let far = apart(joint.center, blow.at);
            // Most would not feel it in the open either.
            if does(far) * joint.area < STIRS * joint.holds() {
                continue;
            }
            let work = does(far + shade(joint.nearest(blow.at))) * joint.area;
            if joint.gives(work, work) {
                self.part(i);
            }
        }
        let mut broken = Vec::new();
        for (place, &piece) in self.pieces.iter().enumerate() {
            let (seat, frame) = (piece.seat(plan), plan.frame(&piece));
            let on = frame.find(blow.at);
            let [lo, hi] = seat.ends().map(|p| p.map(|v| 1e-3 * f32::from(v)));
            let near: V3 = std::array::from_fn(|k| on[k].clamp(lo[k], hi[k]));
            let (far, tough) = (apart(near, on), seat.material.traits().toughness);
            if does(far) < tough {
                continue;
            }
            let does = does(far + shade(frame.place(near)));
            if does < tough {
                continue;
            }
            // Its widest side faces the blow.
            let [_, a, b] = {
                let mut size = seat.size.map(|v| 1e-3 * f32::from(v));
                size.sort_by(f32::total_cmp);
                size
            };
            let own = Blow {
                at: frame.place(near),
                work: does * a * b,
            };
            // Its crater in a stone grows like the cube root of what does it.
            let deep = match seat.breaks() {
                Breaks::Chunks => CRATER * does.cbrt(),
                breaks => breaks.bite(),
            };
            let parts = crack(plan, piece, own, deep, key ^ place as u32);
            if parts != [piece] {
                broken.push((place, parts));
            }
        }
        if !broken.is_empty() {
            self.shake(blow.at);
            self.leave(plan, broken);
        }
    }

    /// Old plaster that comes down, in plates.
    pub fn flake(self, plan: &Plan) -> Vec<Self> {
        let [piece] = self.pieces[..] else {
            return vec![self];
        };
        let seat = piece.seat(plan);
        if seat.breaks() != Breaks::Flakes {
            return vec![self];
        }
        let parts = parts(seat, piece.seat, &plates(seat, piece.cells));
        let alone = |piece| Self {
            pieces: vec![piece],
            ..Self::default()
        };
        parts.into_iter().map(alone).collect()
    }

    /// Break pieces across their longest side, each so far along it on its lattice.
    pub(super) fn snap(&mut self, plan: &Plan, all: &[(usize, f32)]) {
        let halves = |&(place, at): &(usize, f32)| {
            let piece = self.pieces[place];
            let seat = piece.seat(plan);
            self.shake(piece.center(plan));
            let key = u32::from(piece.seat) ^ (0x3a9f << (piece.cells.count() % 13));
            let halves = across(seat, piece.cells, at, key);
            (place, parts(seat, piece.seat, &halves))
        };
        let broken = all.iter().map(halves).collect();
        self.leave(plan, broken);
    }

    /// Put what is left of some pieces in their places. The joints around them are as
    /// weak as they were, and carry as much. A part of a piece touches only what all of
    /// it did, and its other parts.
    pub(super) fn leave(&mut self, plan: &Plan, broken: Vec<(usize, Vec<Piece>)>) {
        let broken: BTreeMap<_, _> = broken.into_iter().collect();
        let mut pieces = Vec::with_capacity(self.pieces.len() + broken.len());
        // Where each of them is now, or its parts are.
        let goes = |(place, piece): (usize, Piece)| {
            let from = pieces.len() as u16;
            match broken.get(&place) {
                Some(parts) => pieces.extend(parts),
                None => pieces.push(piece),
            }
            from..pieces.len() as u16
        };
        let goes: Vec<_> = self.pieces.drain(..).enumerate().map(goes).collect();
        let mut felt = contact::Felt::default();
        let mut meet = |a: u16, b: u16| {
            let both = [a, b].map(|p| &pieces[usize::from(p)]);
            contact::between(plan, both, [a, b], &mut felt)
        };
        let mut joints = Vec::with_capacity(self.joints.len());
        for joint in self.joints.drain(..) {
            let [a, b] = joint.of.map(usize::from);
            if !broken.contains_key(&a) && !broken.contains_key(&b) {
                let of = [a, b].map(|p| goes.get(p).map_or(GROUND, |to| to.start));
                joints.push(Joint { of, ..joint });
                continue;
            }
            let first = joints.len();
            for a in goes[a].clone() {
                match goes.get(b) {
                    Some(b) => joints.extend(b.clone().filter_map(|b| meet(a, b))),
                    None => joints.extend(contact::ground(plan, &pieces[usize::from(a)], a)),
                }
            }
            let new = &mut joints[first..];
            let all: f32 = new.iter().map(|j| j.area).sum();
            for part in new {
                part.left *= joint.left / (joint.area * joint.bond.toughness);
                // They share what the piece carried, which goes on along the same
                // line.
                let share = f64::from(part.area / all);
                let [x, y, z, a, b, c] = joint.force.map(|v| v * share);
                let off = std::array::from_fn(|k| joint.center[k] - part.center[k]);
                let turn = super::cross(off, [x, y, z].map(|v| v as f32));
                let [d, e, f] = turn.map(f64::from);
                part.force = [x, y, z, a + d, b + e, c + f];
            }
        }
        for place in broken.keys() {
            for a in goes[*place].clone() {
                let seat = pieces[usize::from(a)].seat;
                if !self.parted.contains(&[seat, seat]) {
                    joints.extend((goes[*place].start..a).filter_map(|b| meet(a, b)));
                }
            }
        }
        self.pieces = pieces;
        self.joints = joints;
    }
}

/// How far a point is from a box, given by its middle and half of its size.
fn off(point: V3, middle: V3, half: V3) -> f32 {
    let on = |k: usize| point[k] - point[k].clamp(middle[k] - half[k], middle[k] + half[k]);
    apart(std::array::from_fn(on), [0.; 3])
}

/// How far a point on its lattice is from a seat.
pub(super) fn away(seat: &Seat, point: V3) -> f32 {
    let half = seat.size.map(|v| 0.5e-3 * f32::from(v));
    let middle = std::array::from_fn(|k| 1e-3 * f32::from(seat.at[k]) + half[k]);
    off(point, middle, half)
}

/// The one of [`Cluster::near`] that has the voxel closest to a point, no further
/// than `far`.
pub fn closest(
    plan: &Plan,
    near: &[(usize, Piece)],
    point: V3,
    far: f32,
) -> Option<(usize, Piece)> {
    let to = |&(place, piece): &(usize, Piece)| {
        let (seat, on) = (piece.seat(plan), plan.frame(&piece).find(point));
        if away(seat, on) > far {
            return None;
        }
        let half = seat.cell().map(|v| 0.5 * v);
        let cells = piece.cells.iter().map(|i| off(on, seat.middle(i), half));
        let d = cells.fold(f32::MAX, f32::min);
        (d <= far).then_some(((place, piece), d))
    };
    let all = near.iter().filter_map(to);
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(it, _)| it)
}

/// What a blow that goes so deep at most (m) leaves of a piece.
fn crack(plan: &Plan, piece: Piece, blow: Blow, deep: f32, key: u32) -> Vec<Piece> {
    let seat = piece.seat(plan);
    let hit = plan.frame(&piece).find(blow.at);
    let (traits, breaks) = (seat.material.traits(), seat.breaks());
    let (long, cell) = (seat.long(), seat.cell());
    // Work that opens each side of a voxel. Most of what is rolled is hollow.
    let metal = match seat.form {
        Form::Rolled(_) => seat.form.fills(),
        _ => 1.,
    };
    let opens: V3 = std::array::from_fn(|k| {
        let grain = if k == long { traits.grain } else { 1. };
        cell[(k + 1) % 3] * cell[(k + 2) % 3] * metal * traits.toughness * grain
    });
    // How firmly a voxel is held by others.
    let chip = if breaks == Breaks::Chunks { CHIP } else { 1. };
    let held = |cells: &Cells, i: usize| -> f32 {
        let around = beside(seat, i).filter(|&(_, next)| cells.has(next));
        chip * around.map(|(k, _)| opens[k]).sum::<f32>()
    };
    let wide = (0..3).filter(|&k| k != long).map(|k| cell[k]);
    let bite = deep + 0.5 * wide.fold(0., f32::max);
    let mut near: Vec<(f32, usize)> = piece
        .cells
        .iter()
        .map(|i| {
            let mut off: V3 = std::array::from_fn(|k| (seat.middle(i)[k] - hit[k]).abs());
            // A cut goes across the grain, through whatever it meets.
            if traits.grain > 2. {
                off[long] = 3. * (off[long] - 0.5 * cell[long]).max(0.);
            }
            let uneven = 0.75 + 0.5 * roll(key ^ 0x51f1, i as u32);
            (apart(off, [0.; 3]) * uneven, i)
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    // What the blow takes off where it lands.
    let (mut left, mut off) = (piece.cells, Cells::default());
    let mut work = blow.work;
    for (n, &(far, i)) in near.iter().enumerate() {
        let takes = held(&left, i);
        if n > 0 && far > bite || work < takes * (0.3 + 0.7 * roll(key ^ 0x2c1b, i as u32)) {
            break;
        }
        work = (work - takes).max(0.);
        left.take(i);
        off.put(i);
    }
    let sets = match breaks {
        // In one tuft or rag, which hangs on until it falls.
        Breaks::Tears | Breaks::Folds => vec![left, off],
        Breaks::Shatters if off.count() > 0 => shards(seat, piece.cells, hit, key),
        // Whole plates of it come off around it, as far as the work goes.
        Breaks::Flakes => {
            let far = |plate: &Cells| {
                let all = plate.iter().map(|i| apart(seat.middle(i), hit));
                all.fold(f32::MAX, f32::min)
            };
            let [a, b] = faces(seat);
            let one = cell[a] * cell[b] * LOOSE;
            let (mut stays, mut plates) = (left, plates(seat, left));
            plates.sort_by(|a, b| far(a).total_cmp(&far(b)));
            plates.retain(|plate| {
                work -= plate.count() as f32 * one;
                if work > 0. {
                    plate.iter().for_each(|i| stays.take(i));
                }
                work > 0.
            });
            plates.push(stays);
            plates
        }
        Breaks::Crumbles if left.count() >= SHEET && roll(key, 1) < blow.work / CRACKS => {
            sectors(seat, left, hit, key)
        }
        // What comes off is dust and splinters.
        Breaks::Crumbles | Breaks::Shatters => vec![left],
        Breaks::Chunks | Breaks::Splinters => {
            // The crack goes through where there is the least left of it.
            let on = |i: usize| seat.voxel(i)[long];
            let at = (hit[long] - 1e-3 * f32::from(seat.at[long])) / cell[long];
            let slice = |cells: &Cells, v: u8| cells.iter().filter(|&i| on(i) == v).count();
            let near = |v: &u8| (f32::from(*v) + 0.5 - at).abs() < 1.5;
            let slices = (0..seat.grid[long]).filter(near);
            let slices = slices.map(|v| (slice(&left, v), v)).filter(|s| s.0 > 0);
            let Some((count, thin)) = slices.min() else {
                return parts(seat, piece.seat, &[left]);
            };
            let odds = blow.work / (count as f32 * opens[long]);
            let luck = roll(key, 1);
            let goes = if breaks == Breaks::Splinters {
                // Fibres hold until most of them are cut.
                let whole = slice(&seat.cells, thin) as f32;
                odds > 0.3 + 0.6 * luck && count as f32 <= (0.35 + 0.3 * luck) * whole
            } else {
                // Thin ones mostly snap. Others mostly come out of their bed.
                let thin = seat.size.iter().any(|&v| v < 30);
                luck < (0.12 * (odds - RINGS)).min(if thin { 0.9 } else { 0.5 })
            };
            if goes {
                let middle = seat.point(seat.voxel(0).map(|_| f32::from(thin) + 0.5));
                across(seat, left, middle[long], key).to_vec()
            } else if traits.grain > 2. && off.count() > 0 && luck > 0.85 {
                along(seat, left, hit).to_vec()
            } else {
                vec![left]
            }
        }
    };
    // A push breaks nothing.
    if sets == [piece.cells] {
        return vec![piece];
    }
    parts(seat, piece.seat, &sets)
}

/// The voxels next to one, and across which axis.
fn beside(seat: &Seat, i: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    let v = seat.voxel(i);
    let sides = (0..3).flat_map(|k| [(k, 0), (k, 2)]);
    sides.filter_map(move |(k, side)| {
        let mut next = v;
        // One to either side.
        next[k] = (v[k] + side).wrapping_sub(1);
        (next[k] < seat.grid[k]).then(|| (k, seat.index(next)))
    })
}

/// Two parts of something that broke across its longest side, so far along it.
/// Each fibre of a timber breaks elsewhere, and what is not a timber cracks
/// askew.
fn across(seat: &Seat, cells: Cells, at: f32, key: u32) -> [Cells; 2] {
    let (long, cell) = (seat.long(), seat.cell());
    let sides = [(long + 1) % 3, (long + 2) % 3];
    let size = sides.map(|k| f32::from(seat.grid[k]) * cell[k]);
    let fibrous = seat.breaks() == Breaks::Splinters;
    let lean = [2, 3].map(|k| 0.7 * (roll(key, k) - 0.5));
    let mut halves = [Cells::default(); 2];
    let (mut first, mut last) = (f32::MAX, f32::MIN);
    let along = |i: usize| (f32::from(seat.voxel(i)[long]) + 0.5) * cell[long];
    for i in cells.iter() {
        (first, last) = (first.min(along(i)), last.max(along(i)));
    }
    let at = at - 1e-3 * f32::from(seat.at[long]);
    for i in cells.iter() {
        let v = seat.voxel(i);
        let stray = if fibrous {
            let fibre = u32::from(v[sides[0]]) + 256 * u32::from(v[sides[1]]);
            JAGGED * size[0].max(size[1]).min(0.25) * (roll(key ^ 0x7f4a, fibre) - 0.5)
        } else {
            let off = |n: usize| (f32::from(v[sides[n]]) + 0.5) * cell[sides[n]] - 0.5 * size[n];
            lean[0] * off(0)
                + lean[1] * off(1)
                + UNEVEN * cell[long] * (roll(key ^ 0x7f4a, i as u32) - 0.5)
        };
        // Neither part is left with nothing, if there is more than one slice.
        let least = first + 0.1 * cell[long];
        let on = (at + stray).min(last - 0.1 * cell[long]).max(least);
        halves[usize::from(along(i) > on)].put(i);
    }
    halves
}

/// Two parts of a timber that split along its grain where it was hit.
fn along(seat: &Seat, cells: Cells, hit: V3) -> [Cells; 2] {
    let long = seat.long();
    let wide = (0..3).filter(|&k| k != long).max_by_key(|&k| seat.size[k]);
    let wide = wide.unwrap_or(0);
    let mut halves = [Cells::default(); 2];
    for i in cells.iter() {
        halves[usize::from(seat.middle(i)[wide] > hit[wide])].put(i);
    }
    halves
}

/// The two sides of a sheet that are not its thickness.
fn faces(seat: &Seat) -> [usize; 2] {
    let thin = (0..3).min_by_key(|&k| seat.size[k]).unwrap_or(0);
    [(thin + 1) % 3, (thin + 2) % 3]
}

/// Old plaster in the plates that it comes off in. It is cracked all over long
/// before anyone hits it.
fn plates(seat: &Seat, cells: Cells) -> Vec<Cells> {
    let mut plates: BTreeMap<[i32; 2], Cells> = BTreeMap::new();
    for i in cells.iter() {
        let at = faces(seat).map(|k| seat.middle(i)[k] / PLATE);
        let [a, b] = at.map(|v| v.floor() as i32);
        // Each voxel belongs to the closest of some points strewn over the wall.
        let around = (0..9).map(|n| [a + n % 3 - 1, b + n / 3 - 1]);
        let far = |of: &[i32; 2]| {
            let key = (of[0] ^ of[1] << 12) as u32;
            let off = [0, 1].map(|k| of[k] as f32 + roll(key, k as u32) - at[k]);
            off[0].hypot(off[1])
        };
        let of = around.min_by(|a, b| far(a).total_cmp(&far(b)));
        plates.entry(of.unwrap_or_default()).or_default().put(i);
    }
    plates.into_values().collect()
}

/// The parts of a sheet between cracks that run from where it was hit to its
/// edges.
fn sectors(seat: &Seat, cells: Cells, hit: V3, key: u32) -> Vec<Cells> {
    let count = 3 + usize::from(roll(key, 2) < 0.5);
    // Where each crack goes, as a part of a turn.
    let first = roll(key, 3);
    let crack = |n: usize| (n as f32 + 0.6 * roll(key, 4 + n as u32)) / count as f32;
    let mut sets = vec![Cells::default(); count];
    for i in cells.iter() {
        let [x, y] = faces(seat).map(|k| seat.middle(i)[k] - hit[k]);
        let turn = (y.atan2(x) / std::f32::consts::TAU + first).rem_euclid(1.);
        let before = (0..count).filter(|&n| crack(n) < turn).count();
        sets[before % count].put(i);
    }
    sets
}

/// What is left of a pane: some of its rim, which stays where it is held, and a
/// few splinters that fall. All the rest is too small to follow.
fn shards(seat: &Seat, cells: Cells, hit: V3, key: u32) -> Vec<Cells> {
    let wide = faces(seat);
    let mut rim = Cells::default();
    // Each falls from between where it was hit and a corner.
    let mut fall = vec![Cells::default(); 4];
    let ends = seat.ends().map(|p| p.map(|v| 1e-3 * f32::from(v)));
    let cores: Vec<V3> = (0..4)
        .map(|n| {
            std::array::from_fn(|k| {
                let side = wide.iter().position(|&w| w == k).map_or(0, |b| n >> b & 1);
                let part = 0.3 + 0.4 * roll(key, 10 + 3 * n as u32 + k as u32);
                hit[k] + part * (ends[side][k] - hit[k])
            })
        })
        .collect();
    let cell = seat.cell();
    for i in cells.iter() {
        let (v, at) = (seat.voxel(i), seat.middle(i));
        let on_rim = wide.iter().any(|&k| v[k] == 0 || v[k] + 1 == seat.grid[k]);
        // Teeth of a few voxels, with gaps between them.
        let [x, y] = wide.map(|k| u32::from(v[k]) / 3);
        if on_rim && roll(key ^ 0x66d1, x + 64 * y) < 0.38 {
            rim.put(i);
            continue;
        }
        for (core, fall) in cores.iter().zip(&mut fall) {
            let off = wide.map(|k| (at[k] - core[k]) / cell[k]);
            if off[0].hypot(off[1]) < 1.3 {
                fall.put(i);
                break;
            }
        }
    }
    fall.push(rim);
    fall
}

/// Knock the spurs off a broken stone: all that lost more than half of what
/// held it.
fn dress(seat: &Seat, cells: &mut Cells) {
    let around = |cells: &Cells, i: usize| beside(seat, i).filter(|&(_, n)| cells.has(n)).count();
    let mut open: Vec<usize> = cells.iter().collect();
    while let Some(i) = open.pop() {
        let holds = around(cells, i);
        if cells.has(i) && holds > 0 && 2 * holds < around(&seat.cells, i) {
            cells.take(i);
            open.extend(beside(seat, i).map(|(_, next)| next));
        }
    }
}

/// Everything in these sets that hangs together, but for gravel.
pub(super) fn parts(seat: &Seat, of: u16, sets: &[Cells]) -> Vec<Piece> {
    let mut out = Vec::new();
    for set in sets {
        let mut left = *set;
        if seat.breaks() == Breaks::Chunks {
            dress(seat, &mut left);
        }
        while let Some(first) = left.iter().next() {
            left.take(first);
            let (mut cells, mut open) = (Cells::default(), vec![first]);
            while let Some(i) = open.pop() {
                cells.put(i);
                for (_, next) in beside(seat, i) {
                    if left.has(next) {
                        left.take(next);
                        open.push(next);
                    }
                }
            }
            if cells.count() >= gravel(seat) {
                out.push(Piece { seat: of, cells });
            }
        }
    }
    out
}
