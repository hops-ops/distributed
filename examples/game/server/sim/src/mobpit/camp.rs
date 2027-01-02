//! What players build in a room: camps, each on a lattice of its own, and their parts
//! (`distributed_game_world::masonry::camp`). A room keeps a list of these, in the order that
//! they came. With the seed and that list everybody makes the same plan: what the seed brings
//! comes first, so that keeps its seats.
use super::{
    airfield, arms::yard, PitInput, PitRoomContext, RoomMovement, DOOR_HALF, STREET_SOLIDS,
};
use super::{LAYER_PIECE, LAYER_SOLID};
use crate::arena::HALF;
use distributed_game::collide::Colliders;
use distributed_game_world::masonry::{
    camp::{self, Kind, Unit, BAY},
    Frame, Piece, Plan, V3,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// How long one of the list is.
pub const RECORD: usize = 8;
/// A camp is at so many times this (m).
const GRAIN: f32 = 5e-3;
/// How far away somebody builds (m).
pub const REACH: f32 = 8.;
/// How far from what they look at a part may be that they mean (m).
const AIM: f32 = 1.8;
/// How high the lowest platform lies at least over the ground below it (m).
const CLEAR: f32 = 0.05;
/// How far from the edge of a room one builds at most, and from a doorway (m).
const EDGE: f32 = 0.6;
const DOORSTEP: f32 = 3.;
/// How far from a portal (m).
const PORTAL: f32 = 2.5;

/// One of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    /// The lattice of a camp begins there.
    Camp([i16; 3]),
    /// A part of one of the camps before it.
    Part { camp: u8, unit: Unit },
    /// Somebody took down the part of this number.
    Gone(u16),
}

/// The first byte of that. Those of parts are lower.
const GONE: u8 = 0x7f;

impl Record {
    /// A camp at a place in the room.
    pub fn camp(at: V3) -> Self {
        Self::Camp(at.map(|v| (v / GRAIN).round() as i16))
    }

    pub fn write(self) -> [u8; RECORD] {
        match self {
            Self::Camp([x, y, z]) => {
                let ([a, b], [c, d], [e, f]) = (x.to_le_bytes(), y.to_le_bytes(), z.to_le_bytes());
                [0, a, b, c, d, e, f, 0]
            }
            Self::Gone(part) => {
                let [low, high] = part.to_le_bytes();
                [GONE, low, high, 0, 0, 0, 0, 0]
            }
            Self::Part { camp, unit } => {
                let [x, y, z] = unit.at.map(|v| v as u8);
                let [low, high] = unit.own.to_le_bytes();
                let turn = unit.turn;
                [unit.kind as u8 + 1, camp, x, y, z, turn, low, high]
            }
        }
    }

    pub fn read([kind, a, b, c, d, e, f, g]: [u8; RECORD]) -> Option<Self> {
        let Some(kind) = kind.checked_sub(1) else {
            return Some(Self::Camp([[a, b], [c, d], [e, f]].map(i16::from_le_bytes)));
        };
        if kind + 1 == GONE {
            return Some(Self::Gone(u16::from_le_bytes([a, b])));
        }
        Some(Self::Part {
            camp: a,
            unit: Unit {
                kind: *Kind::ALL.get(usize::from(kind))?,
                at: [b, c, d].map(|v| v as i8),
                turn: e,
                own: u16::from_le_bytes([f, g]),
            },
        })
    }
}

/// What somebody asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The first platform of a camp, or another part.
    Build(Record),
    /// Take a part down.
    Take { camp: u8, unit: Unit },
}

/// The first byte of an order to take something down.
const TAKE: u8 = 0x80;

impl Order {
    /// The buttons of a frame that is an order. It moves nothing and has no other meaning.
    const KEYS: u16 = PitInput::BED_TWO | PitInput::NO_COMP | PitInput::DIVE | PitInput::AIM;

    pub fn write(self) -> [u8; RECORD] {
        match self {
            Self::Build(record) => record.write(),
            Self::Take { camp, unit } => {
                let mut out = Record::Part { camp, unit }.write();
                out[0] |= TAKE;
                out
            }
        }
    }

    pub fn read(mut data: [u8; RECORD]) -> Option<Self> {
        let take = data[0] & TAKE > 0;
        data[0] &= !TAKE;
        Some(match Record::read(data)? {
            Record::Part { camp, unit } if take => Self::Take { camp, unit },
            Record::Gone(_) => return None,
            _ if take => return None,
            record => Self::Build(record),
        })
    }

    /// The frame that brings it to the room.
    pub fn input(self) -> PitInput {
        let [a, b] = *self.write().as_chunks::<4>().0 else {
            return PitInput::default();
        };
        PitInput::with_words(Self::KEYS, [a, b].map(u32::from_le_bytes))
    }
}

impl PitInput {
    /// Something to build or to take down.
    pub fn order(self) -> Option<Order> {
        if self.buttons & !Self::EXPLORE != Order::KEYS {
            return None;
        }
        let (low, high) = self.fitting_words()?;
        let ([a, b, c, d], [e, f, g, h]) = (low.to_le_bytes(), high.to_le_bytes());
        Order::read([a, b, c, d, e, f, g, h])
    }
}

/// What was built in a room, and where that is in its plan.
#[derive(Clone, Debug, Default)]
pub struct Built {
    records: Vec<u8>,
    /// How large the plan was before.
    first: [usize; 2],
    /// The lattice of each camp.
    camps: Vec<u16>,
    parts: Vec<Part>,
}

/// One of its parts.
#[derive(Clone, Debug)]
pub struct Part {
    pub camp: u8,
    pub unit: Unit,
    /// What is only its own, and then what it brought of that which others share.
    pub seats: Range<u16>,
    pub shared: Range<u16>,
    /// Somebody took it down.
    pub gone: bool,
}

impl Built {
    /// Bring the plan that it was told of before up to these records. Tells from which seat
    /// on that changed it, if it did.
    pub fn learn(&mut self, plan: &mut Plan, records: &[u8]) -> Option<usize> {
        if self.records == records {
            return None;
        }
        if !records.starts_with(&self.records) {
            plan.cut(self.first);
            *self = Self::default();
        }
        if self.records.is_empty() {
            self.first = plan.size();
        }
        let first = plan.seats.len();
        let new = &records[self.records.len()..];
        let new = new.as_chunks().0.iter().filter_map(|&r| Record::read(r));
        for record in new {
            match record {
                Record::Camp(at) => {
                    self.camps.push(plan.size()[0] as u16);
                    let at = at.map(|v| GRAIN * f32::from(v));
                    plan.join(Plan::new(Frame::level(at)));
                }
                Record::Part { camp, unit } => {
                    let Some(frame) = self.frame(camp) else {
                        continue;
                    };
                    let from = plan.seats.len() as u16;
                    camp::add(plan, frame, &unit);
                    let end = plan.seats.len() as u16;
                    let own = end - unit.lends() as u16;
                    self.parts.push(Part {
                        camp,
                        unit,
                        seats: from..own,
                        shared: own..end,
                        gone: false,
                    });
                }
                Record::Gone(part) => {
                    if let Some(part) = self.parts.get_mut(usize::from(part)) {
                        part.gone = true;
                    }
                }
            }
        }
        self.records = records.to_vec();
        Some(first)
    }

    pub fn records(&self) -> &[u8] {
        &self.records
    }

    pub fn camps(&self) -> usize {
        self.camps.len()
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The lattice of a camp in the plan.
    pub fn frame(&self, camp: u8) -> Option<u16> {
        self.camps.get(usize::from(camp)).copied()
    }

    /// What goes if somebody takes a part down: all that is its own, and what it shares with
    /// none that stands.
    pub fn takes(&self, standing: &[Piece], camp: u8, unit: &Unit) -> Option<BTreeSet<u16>> {
        let near = |p: &&Part| {
            let beside = |k: usize| p.unit.at[k].abs_diff(unit.at[k]) <= 1;
            p.camp == camp && (0..3).all(beside)
        };
        let there: Vec<_> = self.standing(standing).filter(near).collect();
        let part = there.iter().find(|p| p.unit == *unit)?;
        let mut goes: BTreeSet<u16> = part.seats.clone().collect();
        // Who brought it may be gone before those who share it.
        for owner in self.parts.iter().filter(near) {
            let mut only = owner.unit.lent(unit);
            for other in there.iter().filter(|p| p.unit != *unit) {
                let lent = owner.unit.lent(&other.unit);
                only.iter_mut().zip(lent).for_each(|(a, b)| *a &= !b);
            }
            let shared = owner.shared.clone().zip(only);
            goes.extend(shared.filter(|(_, only)| *only).map(|(seat, _)| seat));
        }
        Some(goes)
    }

    /// The number of a part that stands.
    pub fn number(&self, camp: u8, unit: &Unit) -> Option<u16> {
        let is = |p: &Part| !p.gone && p.camp == camp && p.unit == *unit;
        Some(self.parts.iter().rposition(is)? as u16)
    }

    /// Whether somebody took down what stood in a seat.
    pub fn is_taken(&self, seat: u16) -> bool {
        let after = self.parts.partition_point(|p| p.seats.start <= seat);
        let part = after.checked_sub(1).map(|i| &self.parts[i]);
        part.is_some_and(|p| p.gone && seat < p.shared.end)
    }

    /// The records without what nobody needs any more: parts, and camps, without any seat
    /// that is still `used`. Then where the seats of the others are, and where they go.
    pub fn tidy(&self, used: impl Fn(u16) -> bool) -> (Vec<u8>, Vec<(Range<u16>, u16)>) {
        let all = |p: &Part| p.seats.start..p.shared.end;
        let kept = self.parts.iter().filter(|p| all(p).any(&used));
        let kept: Vec<_> = kept.collect();
        let (mut records, mut moves) = (Vec::new(), Vec::new());
        let mut camps = BTreeMap::new();
        let begins = self.records.as_chunks().0.iter().copied();
        let begins = begins.filter_map(Record::read);
        let begins = begins.filter(|r| matches!(r, Record::Camp(_)));
        for (camp, begin) in (0..).zip(begins) {
            if kept.iter().any(|p| p.camp == camp) {
                camps.insert(camp, camps.len() as u8);
                records.extend(begin.write());
            }
        }
        let mut next = self.first[1] as u16;
        for (number, part) in (0..).zip(kept) {
            let (camp, unit) = (camps[&part.camp], part.unit);
            records.extend(Record::Part { camp, unit }.write());
            if part.gone {
                records.extend(Record::Gone(number).write());
            }
            moves.push((all(part), next));
            next += all(part).len() as u16;
        }
        (records, moves)
    }

    /// The first seat of what was built, if anything was.
    pub fn first(&self) -> Option<usize> {
        (!self.records.is_empty()).then_some(self.first[1])
    }

    /// The parts of which something stands that is only theirs.
    pub fn standing<'a>(&'a self, standing: &'a [Piece]) -> impl Iterator<Item = &'a Part> + 'a {
        let seats: BTreeSet<u16> = match self.parts.first() {
            Some(part) => (standing.iter().map(|p| p.seat))
                .filter(|&seat| seat >= part.seats.start)
                .collect(),
            None => BTreeSet::new(),
        };
        let there = move |p: &&Part| seats.range(p.seats.clone()).next().is_some();
        self.parts.iter().filter(|p| !p.gone).filter(there)
    }
}

/// The plan of a room in which nothing is built of pieces.
pub fn bare() -> Plan {
    Plan::new(Frame::level([0.; 3]))
}

/// Which way a side looks.
fn ahead(turn: u8) -> [i8; 2] {
    [[0, -1], [1, 0], [0, 1], [-1, 0]][usize::from(turn % 4)]
}

/// What stands of a camp, by what it is and where.
struct Stands(BTreeSet<(Kind, [i8; 3], u8)>);

impl Stands {
    fn of<'a>(parts: impl Iterator<Item = &'a Part>) -> Self {
        Self(
            parts
                .map(|p| (p.unit.kind, p.unit.at, p.unit.turn))
                .collect(),
        )
    }

    fn any(&self, kind: Kind, at: [i8; 3]) -> bool {
        (0..4).any(|turn| self.0.contains(&(kind, at, turn)))
    }

    /// Whether there is something to stand on.
    fn platform(&self, [x, y, z]: [i8; 3]) -> bool {
        match z {
            0 => self.any(Kind::Foundation, [x, y, z]),
            _ => self.any(Kind::Floor, [x, y, z]) || self.any(Kind::Stairs, [x, y, z - 1]),
        }
    }

    /// Whether there is a wall on a side, whichever way it looks.
    fn wall(&self, [x, y, z]: [i8; 3], turn: u8) -> bool {
        let [dx, dy] = ahead(turn);
        let both = [([x, y, z], turn % 4), ([x + dx, y + dy, z], (turn + 2) % 4)];
        both.into_iter().any(|(at, turn)| {
            let is = |kind| self.0.contains(&(kind, at, turn));
            is(Kind::Wall) || is(Kind::Door) || is(Kind::Window)
        })
    }

    /// Whether a unit has something to begin from there, and nothing is in its place.
    fn welcomes(&self, unit: &Unit) -> bool {
        let ([x, y, z], turn) = (unit.at, unit.turn);
        let beside = |turn| {
            let [dx, dy] = ahead(turn);
            [x + dx, y + dy, z]
        };
        let all = |f: &dyn Fn(u8) -> bool| (0..4).any(f);
        match unit.kind {
            Kind::Foundation => !self.platform(unit.at) && all(&|t| self.platform(beside(t))),
            Kind::Floor => {
                let walls = all(&|t| self.wall([x, y, z - 1], t));
                z > 0 && !self.platform(unit.at) && (walls || all(&|t| self.platform(beside(t))))
            }
            Kind::Stairs => self.platform(unit.at) && !self.platform([x, y, z + 1]),
            // They lead up to the platform behind them.
            Kind::Steps => {
                let to = beside(turn + 2);
                z == 0
                    && !self.platform(unit.at)
                    && self.platform(to)
                    && !self.any(unit.kind, unit.at)
            }
            Kind::Post => {
                let corner =
                    self.platform(unit.at) && !self.0.contains(&(unit.kind, unit.at, turn));
                corner && !self.wall(unit.at, turn) && !self.wall(unit.at, turn + 3)
            }
            Kind::Wall | Kind::Door | Kind::Window => {
                self.platform(unit.at) && !self.wall(unit.at, turn)
            }
            Kind::Roof => {
                self.platform(unit.at)
                    && !self.any(unit.kind, unit.at)
                    && !self.platform([x, y, z + 1])
                    && all(&|t| self.wall(unit.at, t))
            }
            Kind::Left | Kind::Right => {
                let is = |kind| self.0.contains(&(kind, unit.at, turn));
                is(Kind::Roof) && !is(unit.kind)
            }
        }
    }
}

/// Somebody who builds looks along `way` from `eye`.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub eye: V3,
    pub way: V3,
}

impl Look {
    /// How far a place is from what they look at, a little more the further away it is.
    fn off(&self, at: V3) -> Option<f32> {
        let to: V3 = std::array::from_fn(|k| at[k] - self.eye[k]);
        let dot = |a: V3, b: V3| (0..3).map(|k| a[k] * b[k]).sum::<f32>();
        let far = dot(to, self.way);
        let side = (dot(to, to) - far * far).max(0.).sqrt();
        (far > 0. && dot(to, to) < REACH * REACH && side < AIM).then_some(side + 0.1 * far)
    }

    /// By how many quarter turns the side of something faces them.
    fn front(&self) -> u8 {
        let [x, y, _] = self.way;
        match x.abs() > y.abs() {
            true => 1 + 2 * u8::from(x > 0.),
            false => 2 * u8::from(y < 0.),
        }
    }

    /// What they would build there, turned by so many quarters: what fits to a camp, or the
    /// first platform of a new one on the `ground`.
    pub fn build(
        &self,
        plan: &Plan,
        built: &Built,
        standing: &[Piece],
        kind: Kind,
        turned: u8,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Option<Order> {
        let there: Vec<_> = built.standing(standing).collect();
        let near = {
            let fits = (0..built.camps() as u8).filter_map(|camp| {
                let on = plan.frames[usize::from(built.frame(camp)?)];
                let stands = Stands::of(there.iter().copied().filter(|p| p.camp == camp));
                let units = self.around(&on, kind, turned);
                let fits = units.filter(|unit| stands.welcomes(unit));
                let fits = fits.filter_map(|u| Some((self.off(on.place(u.middle()))?, u)));
                let (off, unit) = fits.min_by(|a, b| a.0.total_cmp(&b.0))?;
                Some((off, Record::Part { camp, unit }))
            });
            fits.min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let record = match near {
            Some((_, record)) => record,
            None if kind == Kind::Foundation => self.start(ground)?,
            None => return None,
        };
        Some(Order::Build(record))
    }

    /// The units of a kind that are close to them on some lattice.
    fn around(&self, on: &Frame, kind: Kind, turned: u8) -> impl Iterator<Item = Unit> {
        let bay = 1e-3 * f32::from(BAY);
        let [x, y, _] = on.find(self.eye).map(|v| (v / bay).floor() as i8);
        let front = self.front();
        let [far, high] = camp::REACH;
        // Walls and posts go where one looks, and the others face as one likes.
        let turns = match kind {
            Kind::Wall | Kind::Door | Kind::Window | Kind::Post | Kind::Left | Kind::Right => 0..4,
            _ => (front + turned) % 4..(front + turned) % 4 + 1,
        };
        let bays = move |v: i8| v.saturating_sub(4).max(-far)..=v.saturating_add(4).min(far);
        (0..high)
            .flat_map(move |z| bays(y).flat_map(move |y| bays(x).map(move |x| [x, y, z])))
            .flat_map(move |at| {
                turns.clone().map(move |turn| Unit {
                    kind,
                    at,
                    turn,
                    own: 0,
                })
            })
    }

    /// The first platform of a camp where they look at the ground.
    fn start(&self, ground: impl Fn(f32, f32) -> Option<f32>) -> Option<Record> {
        let at = |far: f32| -> V3 { std::array::from_fn(|k| self.eye[k] + far * self.way[k]) };
        let below = |far: &f32| {
            let [x, y, z] = at(*far);
            ground(x, y).is_some_and(|g| z < g)
        };
        let steps = (1..).map(|i| 0.1 * i as f32);
        let far = steps
            .take_while(|far| *far < REACH)
            .find(below)
            .unwrap_or(0.6 * REACH);
        let half = 0.5e-3 * f32::from(BAY);
        let [x, y, _] = at(far);
        let corner = [x - half, y - half];
        let high = footing(corner).filter_map(|[x, y]| ground(x, y));
        let high = high.reduce(f32::max)?;
        // The top of what it stands on is over the highest of it.
        let low = high + CLEAR - 1e-3 * f32::from(camp::PIER);
        Some(Record::camp([corner[0], corner[1], low]))
    }

    /// The part of a camp that they look at.
    pub fn take(&self, plan: &Plan, built: &Built, standing: &[Piece]) -> Option<Order> {
        let off = |p: &Part| {
            let on = plan.frames[usize::from(built.frame(p.camp)?)];
            self.off(on.place(p.unit.middle()))
        };
        let near = built.standing(standing).filter_map(|p| Some((off(p)?, p)));
        let (_, part) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(Order::Take {
            camp: part.camp,
            unit: part.unit,
        })
    }
}

/// Why nothing can be built at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Nobody builds in this room.
    Here,
    /// Too close to the edge of the room.
    Edge,
    /// In the way of who comes through a doorway or a portal.
    Way,
    /// Something else is there.
    Solid,
    /// The ground is too high or too low for it.
    Ground,
}

impl Refusal {
    /// What a player reads.
    pub fn why(self) -> &'static str {
        match self {
            Self::Here => "Nobody builds here",
            Self::Edge => "Too close to the edge of this area",
            Self::Way => "The way through stays clear",
            Self::Solid => "Something is in the way",
            Self::Ground => "The ground is too uneven there",
        }
    }
}

/// [`RoomMovement::refuses`], as far as this client knows the room.
pub fn refusal(context: PitRoomContext, plan: &Plan, new: (u16, &Unit, usize)) -> Option<Refusal> {
    super::in_aimed_room(context, |room| room.refuses(&room.ground, plan, new))
}

impl RoomMovement {
    /// Whether the room itself, with these `solids`, is against a unit on some lattice of a
    /// plan, whose seats are the last ones there from the `first` one on.
    pub fn refuses(
        &self,
        solids: &Colliders,
        plan: &Plan,
        (frame, unit, first): (u16, &Unit, usize),
    ) -> Option<Refusal> {
        let room = (self.context.x, self.context.y);
        if yard::practice(room) || room == airfield::ROOM || !self.layout.city.is_empty() {
            return Some(Refusal::Here);
        }
        // Like the steps of a player, from one place to the next one.
        const STEP: f32 = 0.3;
        let others = (STREET_SOLIDS | LAYER_SOLID) & !LAYER_PIECE;
        let level = |x, y| self.ground.terrain()?.height_at([x, y]).map(|g| g.0);
        for seat in &plan.seats[first..] {
            let [lo, hi] = plan.box_of(seat);
            if (0..2).any(|k| lo[k] < EDGE - HALF || hi[k] > HALF - EDGE) {
                return Some(Refusal::Edge);
            }
            let door = |k: usize| {
                let deep = HALF - DOORSTEP;
                lo[1 - k] < DOOR_HALF && hi[1 - k] > -DOOR_HALF && (lo[k] < -deep || hi[k] > deep)
            };
            let portal = self.portal.is_some_and(|p| {
                let off = |at: f32, k: usize| (lo[k] - at).max(at - hi[k]).max(0.);
                off(p.x, 0).hypot(off(p.y, 1)) < PORTAL
            });
            if door(0) || door(1) || portal {
                return Some(Refusal::Way);
            }
            let middle = [0, 1].map(|k| 0.5 * (lo[k] + hi[k]));
            let lowest = plan.is_lowest(seat);
            if lowest && level(middle[0], middle[1]).is_none_or(|g| g < lo[2]) {
                return Some(Refusal::Ground);
            }
            let counts = [0, 1].map(|k| ((hi[k] - lo[k]) / STEP).ceil().max(1.));
            let along = |k: usize| {
                let step = (hi[k] - lo[k]) / counts[k];
                (0..counts[k] as u32).map(move |i| lo[k] + step * (i as f32 + 0.5))
            };
            let radius = 0.5
                * [0, 1]
                    .map(|k| (hi[k] - lo[k]) / counts[k])
                    .into_iter()
                    .fold(0., f32::max);
            let taken = |x, y| solids.overlaps([x, y], radius, [lo[2], hi[2]], others);
            if along(0).any(|x| along(1).any(|y| taken(x, y))) {
                return Some(Refusal::Solid);
            }
        }
        // No earth comes through a floor.
        let [x, y, top] = plan.frames[usize::from(frame)].place(unit.corner());
        let high = |[x, y]: [f32; 2]| level(x, y).is_some_and(|g| g > top);
        let floor = matches!(unit.kind, Kind::Foundation | Kind::Floor);
        (floor && footing([x, y]).any(high)).then_some(Refusal::Ground)
    }
}

/// Places below a platform whose corner is there.
fn footing([x, y]: [f32; 2]) -> impl Iterator<Item = [f32; 2]> {
    const COUNT: usize = 8;
    let step = 1e-3 * f32::from(BAY) / COUNT as f32;
    (0..=COUNT * COUNT + 2 * COUNT).map(move |i| {
        let [i, j] = [i % (COUNT + 1), i / (COUNT + 1)];
        [x + step * i as f32, y + step * j as f32]
    })
}

#[cfg(test)]
mod tests {
    use super::super::DEFAULT_SEED;
    use super::*;
    use distributed_game_world::masonry::camp::Trial;

    /// A room with nothing built of pieces, and one with a house.
    fn rooms() -> [RoomMovement; 2] {
        [(0, 0), (1, 2)].map(|(x, y)| {
            RoomMovement::new(PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            })
        })
    }

    /// Somebody builds: what they look at from where, and what they have in their hands.
    struct Builder {
        room: RoomMovement,
        plan: Plan,
        built: Built,
        standing: Vec<Piece>,
    }

    impl Builder {
        fn new(room: RoomMovement) -> Self {
            let plan = room.ruin().cloned().unwrap_or_else(bare);
            Self {
                standing: plan.built().pieces,
                plan,
                built: Built::default(),
                room,
            }
        }

        fn level(&self, x: f32, y: f32) -> Option<f32> {
            Some(self.room.ground().terrain()?.height_at([x, y])?.0)
        }

        fn sees(&self, from: V3, at: V3, kind: Kind, turned: u8) -> Option<Order> {
            let way: V3 = std::array::from_fn(|k| at[k] - from[k]);
            let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
            let look = Look {
                eye: from,
                way: way.map(|v| v / long),
            };
            let ground = |x, y| self.level(x, y);
            look.build(
                &self.plan,
                &self.built,
                &self.standing,
                kind,
                turned,
                ground,
            )
        }

        /// Do as the room does, but for the weight.
        fn builds(&mut self, order: Order) -> Result<(), String> {
            let Order::Build(record) = order else {
                panic!("{order:?}");
            };
            let mut records = self.built.records().to_vec();
            let unit = match record {
                Record::Camp(_) => {
                    records.extend(record.write());
                    Unit {
                        kind: Kind::Foundation,
                        at: [0; 3],
                        turn: 0,
                        own: 0,
                    }
                }
                Record::Part { unit, .. } => unit,
                Record::Gone(_) => panic!("no order"),
            };
            let (mut plan, mut built) = (self.plan.clone(), self.built.clone());
            built.learn(&mut plan, &records);
            let camp = match record {
                Record::Camp(_) => built.camps() as u8 - 1,
                Record::Part { camp, .. } => camp,
                Record::Gone(_) => panic!("no order"),
            };
            let frame = built.frame(camp).unwrap();
            let all = distributed_game_world::masonry::Cluster::of(
                &plan,
                self.standing.clone(),
                BTreeSet::new(),
            );
            let trial = Trial::new(&plan, &all, frame, unit).map_err(|no| format!("{no:?}"))?;
            let solids = self.room.colliders();
            let unit = trial.unit;
            let no = self
                .room
                .refuses(&solids, &trial.plan, (frame, &unit, trial.first));
            if let Some(no) = no {
                return Err(format!("{no:?}"));
            }
            records.extend(Record::Part { camp, unit }.write());
            self.built.learn(&mut self.plan, &records);
            let plan = &self.plan;
            assert!(*plan == trial.plan);
            let new = trial.first as u16..plan.seats.len() as u16;
            self.standing.extend(new.map(|seat| plan.whole(seat)));
            Ok(())
        }
    }

    #[test]
    fn an_order_fits_into_a_frame_that_means_nothing_else() {
        let all = (0..200).map(|i: i32| {
            let unit = Unit {
                kind: Kind::ALL[i as usize % 11],
                at: [i % 13 - 6, i % 11 - 5, i % 4].map(|v| v as i8),
                turn: (i % 4) as u8,
                own: (i * 977 % 4096) as u16,
            };
            let camp = (i % 7) as u8;
            match i % 3 {
                0 => Order::Build(Record::camp([i as f32 * 0.17 - 17., 15.3, -3.3])),
                1 => Order::Build(Record::Part { camp, unit }),
                _ => Order::Take { camp, unit },
            }
        });
        for order in all {
            use distributed_game::GameInput;
            assert_eq!(Order::read(order.write()), Some(order));
            let input = order.input();
            let sent = PitInput::from_payload(&input.to_payload()).unwrap();
            assert_eq!(sent.order(), Some(order));
            let explores = PitInput {
                buttons: sent.buttons | PitInput::EXPLORE,
                ..sent
            };
            assert_eq!(explores.order(), Some(order));
            assert!(sent.fitting().is_none() && sent.companion().is_none() && !sent.ready());
            assert!(sent.firearm().is_none() && sent.sowing().is_none() && !sent.guard());
            assert!(!sent.fight_frame() && sent.fight().is_none() && !sent.sprint());
            assert_eq!(sent.controls(), PitInput::default());
        }
    }

    #[test]
    fn a_hut_is_built_by_looking_at_where_its_parts_go() {
        use Kind::*;
        for room in rooms() {
            let mut b = Builder::new(room);
            let had = b.plan.seats.len();
            // A clear place for it, and somebody who stands south of that.
            let first = (-12..=12).flat_map(|x| (-12..=12).map(move |y| [x, y]));
            let first = first.map(|p| p.map(|v| v as f32)).find_map(|[x, y]| {
                let (from, at) = (b.level(x, y - 5.)?, b.level(x, y)?);
                let order = b.sees([x, y - 5., from + 1.5], [x, y, at], Foundation, 0)?;
                b.builds(order).is_ok().then_some([x, y])
            });
            let [x, y] = first.expect("a place for a hut");
            assert_eq!((b.built.camps(), b.built.parts().len()), (1, 1));
            let plan = &b.plan;
            let on = plan.frames[usize::from(b.built.frame(0).unwrap())];
            let unit = b.built.parts()[0].unit;
            let [_, _, top] = on.place(unit.corner());
            let ground = footing([x - 1.22, y - 1.22]).map(|[x, y]| b.level(x, y).unwrap());
            let over = top - ground.fold(f32::MIN, f32::max);
            assert!((0.3..0.36).contains(&over), "{over}");
            let inside = [x, y, top + 1.5];
            let wall = |dx: f32, dy: f32| [x + 1.22 * dx, y + 1.22 * dy, top + 1.2];
            for (kind, at) in [
                (Door, wall(0., -1.)),
                (Wall, wall(1., 0.)),
                (Window, wall(0., 1.)),
                (Wall, wall(-1., 0.)),
            ] {
                let order = b.sees(inside, at, kind, 0).unwrap();
                assert_eq!(b.builds(order), Ok(()), "{kind:?}");
            }
            let sides: BTreeSet<_> = b.built.parts()[1..].iter().map(|p| p.unit.turn).collect();
            assert_eq!(sides.len(), 4);
            // Nothing more goes into the same places.
            let again = b.sees(inside, wall(0., -1.), Wall, 0);
            assert_eq!(again, None);
            let order = b.sees(inside, [x, y, top + 3.], Floor, 0).unwrap();
            assert_eq!(b.builds(order), Ok(()));
            // The same list makes the same plan in a room that knows nothing of it.
            let mut plan = b.room.ruin().cloned().unwrap_or_else(bare);
            let mut built = Built::default();
            assert_eq!(built.learn(&mut plan, b.built.records()), Some(had));
            assert_eq!(built.learn(&mut plan, b.built.records()), None);
            assert!(plan == b.plan);
            assert!(plan.seats.len() > had + 200);
            // And a shorter one brings it back to that.
            let few = &b.built.records()[..3 * RECORD];
            assert_eq!(built.learn(&mut plan, few), Some(had));
            assert_eq!(built.parts().len(), 2);
            built.learn(&mut plan, &[]);
            assert_eq!(plan.seats.len(), had);
        }
    }

    #[test]
    fn nobody_builds_in_a_doorway_or_into_a_rock() {
        use std::collections::BTreeMap;
        let [room, _] = rooms();
        let solids = room.colliders();
        let level = |x: f32, y: f32| room.ground().terrain()?.height_at([x, y]).map(|g| g.0);
        let unit = Unit {
            kind: Kind::Foundation,
            at: [0; 3],
            turn: 0,
            own: u16::MAX,
        };
        let mut count = BTreeMap::<String, usize>::new();
        for x in -19..=19 {
            for y in -19..=19 {
                let [x, y] = [x, y].map(|v| v as f32);
                let corner = [x - 1.22, y - 1.22, level(x, y).unwrap() - 1.45];
                let mut plan = Plan::new(Frame::level(corner));
                camp::add(&mut plan, 0, &unit);
                let no = room.refuses(&solids, &plan, (0, &unit, 0));
                *count.entry(format!("{no:?}")).or_default() += 1;
                let edge = x.abs().max(y.abs());
                if edge > 18.1 {
                    let out = matches!(no, Some(Refusal::Edge | Refusal::Way));
                    assert!(out, "{x} {y}: {no:?}");
                } else if edge > 16. && x.abs().min(y.abs()) < 3.5 {
                    assert_eq!(no, Some(Refusal::Way), "{x} {y}");
                }
            }
        }
        println!("{count:?}");
        assert!(count["None"] > 300);
        assert!(count["Some(Solid)"] > 5 && count["Some(Ground)"] > 30);
        // Nobody builds where one only shoots at targets.
        let range = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: yard::RANGE.0,
            y: yard::RANGE.1,
        });
        let plan = Plan::new(Frame::level([0.; 3]));
        let no = range.refuses(&solids, &plan, (0, &unit, 0));
        assert_eq!(no, Some(Refusal::Here));
    }
}
