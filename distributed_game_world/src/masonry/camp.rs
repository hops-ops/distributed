//! What players build, a bay at a time: platforms on piers, posts at the corners
//! of each bay, walls of sticks and boards that fill the space between two of
//! them, and roofs of tin. Posts and beams are of oak, and pegged. All of a camp
//! is on one lattice, so what stands beside each other is nailed together, whoever
//! built it and when.
use super::{
    about, facing,
    house::{
        carpentry::{self, parts, Opening, Wall},
        cladding::{around, upright, Sheet},
        joinery,
    },
    material::{DECKING, SQUARED, UNLIT},
    union,
    workshop::steel,
    Cluster, Form, Frame, Load, Material, Piece, Plan, Seat, V3,
};
use std::collections::BTreeSet;
use Material::{Concrete, Glass, Oak, Pine, Plywood};

/// A bay is as long and as deep as this, and a storey as high (mm).
pub const BAY: i16 = 2440;
pub const STOREY: i16 = 2700;
/// How far a camp goes from its first bay, in bays and storeys.
pub const REACH: [i8; 2] = [6, 4];

const TWO: i16 = 38;
const FOUR: i16 = 89;
const SIX: i16 = 140;
/// Half of a post.
const HALF: i16 = SIX / 2;
const PLANK: i16 = 28;
/// How thick a platform is, and how high it lies over the foot of its piers.
const FLOOR: i16 = 280;
pub const PIER: i16 = 1500;
const PIER_WIDE: i16 = 300;
/// The top of the lowest platform.
const LEVEL: i16 = PIER + FLOOR;
/// How high a post is, from one platform to the next. A wall does not touch the upper one,
/// and what only covers it neither, or they would carry what is above.
const HIGH: i16 = STOREY - FLOOR;
const COVER: [i16; 2] = [2, HIGH - 2];

/// A wall from the outside in, from the middle between its posts: battens,
/// boards, studs, and a sheet. Together they are as thick as a post.
const BOARD: i16 = 19;
const SHEET: i16 = 12;
const BOARDS: i16 = BOARD - HALF;
const STUDS: i16 = BOARDS + BOARD;
const SHEETS: i16 = STUDS + FOUR;
/// How many boards are between two posts.
const ROW: i16 = 10;
/// Trim around what is open, and a batten.
const TRIM: i16 = 89;
const BATTEN: i16 = 50;

/// The roof rises by three for every four. So high is the underside of its
/// rafters over the line between two posts.
const PITCH: f32 = 0.643_501_1;
const EAVE: i16 = FOUR - 16;
const TAIL: i16 = 310;

/// What a player can add.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// A platform on four piers. A camp begins with one.
    Foundation,
    /// A platform on top of walls and posts.
    Floor,
    /// From one storey to the next, with the frame of a platform up there.
    Stairs,
    /// From the ground to the lowest platform.
    Steps,
    Post,
    Wall,
    Door,
    Window,
    /// Half of a roof. It rises from the side that it faces.
    Roof,
    /// What closes the left end of that, and the right one.
    Left,
    Right,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Foundation,
        Self::Floor,
        Self::Stairs,
        Self::Steps,
        Self::Post,
        Self::Wall,
        Self::Door,
        Self::Window,
        Self::Roof,
        Self::Left,
        Self::Right,
    ];
}

/// One of them, and where it is in its camp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Unit {
    pub kind: Kind,
    /// Its bay, and its storey.
    pub at: [i8; 3],
    /// Which side of the bay it faces, by quarter turns against the clock.
    pub turn: u8,
    /// What it brings of that which it shares with its neighbours, a bit for each: a wall
    /// the posts at its left and its right end, and a platform the beams at its front,
    /// right, back and left, then the blocks at its corners, from the front left one on,
    /// and the piers under those. So do stairs for the storey above.
    pub own: u16,
}

impl Unit {
    /// Whether there can be one in this place: piers and the steps beside them begin on the
    /// ground, and a floor on walls.
    pub fn belongs(&self) -> bool {
        let [x, y, storey] = self.at;
        let [far, high] = REACH;
        let low = match self.kind {
            Kind::Foundation | Kind::Steps => storey == 0,
            Kind::Floor => storey > 0,
            _ => storey >= 0,
        };
        low && storey < high && x.abs() <= far && y.abs() <= far && self.turn < 4
    }

    /// The corner of its bay, as high as what one stands on there, on the lattice of its
    /// camp (m).
    pub fn corner(&self) -> V3 {
        let [x, y, storey] = self.at.map(i16::from);
        [x * BAY, y * BAY, LEVEL + storey * STOREY].map(|v| 1e-3 * f32::from(v))
    }

    /// The middle of what one looks at to choose it, on the lattice of its camp (m).
    pub fn middle(&self) -> V3 {
        let side = self.side();
        let on = |along: i16, deep: i16, up: i16| {
            let [x, y] = side.place(along, deep);
            [x, y, side.up + up].map(|v| 1e-3 * f32::from(v))
        };
        let half = BAY / 2;
        match self.kind {
            Kind::Foundation | Kind::Floor => on(half, half, 0),
            Kind::Stairs => on(half, half, STOREY / 2),
            Kind::Steps => on(half, half, -PIER / 2),
            Kind::Post => on(0, 0, HIGH / 2),
            Kind::Wall | Kind::Door | Kind::Window => on(half, 0, HIGH / 2),
            Kind::Roof => on(half, half, HIGH + BAY / 2),
            Kind::Left => on(0, half, HIGH + BAY / 3),
            Kind::Right => on(BAY, half, HIGH + BAY / 3),
        }
    }

    /// The side that it faces, from the top of the platform below it.
    fn side(&self) -> Wall {
        let [x, y, storey] = self.at.map(i16::from);
        let [x, y] = [x * BAY, y * BAY];
        let corner = match self.turn {
            0 => [x, y],
            1 => [x + BAY, y],
            2 => [x + BAY, y + BAY],
            _ => [x, y + BAY],
        };
        Wall {
            up: LEVEL + storey * STOREY,
            ..Wall::new(corner, self.turn, BAY, 0)
        }
    }

    /// Its pieces on the lattice of its camp, and those on others, which are on that one.
    fn build(&self) -> (Vec<Seat>, Vec<(Frame, Vec<Seat>)>) {
        let side = self.side();
        let on = |up| Wall {
            up: side.up + up,
            ..side
        };
        let mut out = Vec::new();
        match self.kind {
            Kind::Foundation | Kind::Floor => out.extend(self.deck()),
            Kind::Stairs => out.extend(flight(&side, 12, STOREY, 206)),
            Kind::Steps => out.extend(flight(&on(-LEVEL), 7, LEVEL, 300)),
            Kind::Post => out.push(post(&side, 0)),
            Kind::Wall => out.extend(wall(&side, None)),
            Kind::Door => out.extend(wall(&side, Some((DOOR, false)))),
            Kind::Window => out.extend(wall(&side, Some((WINDOW, true)))),
            Kind::Roof => return roof(&on(HIGH)),
            Kind::Left | Kind::Right => return (out, gable(&on(HIGH), self.kind == Kind::Left)),
        }
        let own = self
            .shared()
            .into_iter()
            .filter(|(bit, _)| self.own >> bit & 1 > 0);
        out.extend(own.map(|(_, seat)| seat));
        (out, Vec::new())
    }

    /// What it shares with its neighbours, by the bit of `own`.
    fn shared(&self) -> Vec<(usize, Seat)> {
        let mut out = Vec::new();
        let up = match self.kind {
            Kind::Foundation | Kind::Floor => -FLOOR,
            Kind::Stairs => STOREY - FLOOR,
            Kind::Wall | Kind::Door | Kind::Window => {
                let side = self.side();
                return vec![(0, post(&side, 0)), (1, post(&side, BAY))];
            }
            _ => return out,
        };
        for i in 0..4 {
            let edge = Self {
                turn: i as u8,
                ..*self
            }
            .side();
            let put = |at: [i16; 3], size, material| {
                edge.seat([at[0], at[1], up + at[2]], size, material)
            };
            let beam = put([HALF, -HALF, 0], [BAY - SIX, SIX, FLOOR], Oak);
            out.push((i, beam.paint(SQUARED)));
            let block = put([-HALF, -HALF, 0], [SIX, SIX, FLOOR], Oak);
            out.push((4 + i, block.paint(SQUARED)));
            if self.kind == Kind::Foundation {
                let size = [PIER_WIDE, PIER_WIDE, PIER];
                let at = [-PIER_WIDE / 2, -PIER_WIDE / 2, -PIER];
                out.push((8 + i, put(at, size, Concrete)));
            }
        }
        out
    }

    /// Boards at the side of two beams, joists on those, and planks. Nothing touches the two
    /// other beams, or it would carry what they do.
    fn deck(&self) -> Vec<Seat> {
        let mut out = Vec::new();
        let on = self.side();
        let put = |at: [i16; 3], size| on.seat([at[0], at[1], at[2] - FLOOR], size, Pine);
        let (long, joist) = (BAY - SIX, FLOOR - PLANK - SIX);
        for d in [HALF, BAY - HALF - TWO] {
            out.push(put([HALF, d, joist - FOUR], [long, TWO, FOUR]));
        }
        let (from, within) = (HALF + 2, long - 4);
        out.extend((0..5).map(|i| {
            let a = from + i * (within - TWO) / 4;
            put([a, HALF, joist], [TWO, long, SIX])
        }));
        let planks = parts([from, from + within], 12);
        let plank = |[d, wide]: [i16; 2]| put([from, d, FLOOR - PLANK], [within, wide, PLANK]);
        out.extend(planks.map(|part| plank(part).paint(DECKING)));
        out
    }
}

impl Unit {
    /// How many of its seats, the last ones, are of what it shares.
    pub fn lends(&self) -> usize {
        let own = |(bit, _): &(usize, Seat)| self.own >> bit & 1 > 0;
        self.shared().iter().filter(|s| own(s)).count()
    }

    /// Which of those another unit of the same camp uses as well, in that order.
    pub fn lent(&self, other: &Self) -> Vec<bool> {
        let theirs = other.shared();
        let same = |s: &Seat| theirs.iter().any(|(_, t)| (s.at, s.size) == (t.at, t.size));
        let own = self.shared().into_iter();
        own.filter(|(bit, _)| self.own >> bit & 1 > 0)
            .map(|(_, seat)| same(&seat))
            .collect()
    }
}

/// Add one to a plan, in which its camp has this lattice. What was there before
/// keeps its number.
pub fn add(plan: &mut Plan, camp: u16, unit: &Unit) {
    let (own, others) = unit.build();
    plan.seats.extend(own.into_iter().map(|s| s.on(camp)));
    for (frame, seats) in others {
        plan.frames.push(frame.on(&plan.frames[usize::from(camp)]));
        let number = plan.frames.len() as u16 - 1;
        plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    }
}

/// Why something cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Something is where it would be.
    Taken,
    /// Nothing holds it.
    Loose,
    /// It would come down, or bring something down.
    Weak,
}

/// Find out what a unit has to bring, among all that stands. It shares what its
/// neighbours have, and nothing else may be where it will be.
pub fn fit(plan: &Plan, standing: &[Piece], camp: u16, unit: Unit) -> Result<Unit, No> {
    if !unit.belongs() {
        return Err(No::Loose);
    }
    let shared = unit.shared();
    let mut unit = Unit {
        own: shared.iter().fold(0, |own, (bit, _)| own | 1 << bit),
        ..unit
    };
    let mut all = plan.clone();
    add(&mut all, camp, &unit);
    let new: Vec<_> = (plan.seats.len()..all.seats.len())
        .map(|seat| all.whole(seat as u16))
        .map(|piece| (piece, all.box_of(piece.seat(&all))))
        .collect();
    let boxes = new.iter().map(|(_, around)| *around);
    let whole = boxes.reduce(union).ok_or(No::Taken)?;
    for piece in standing {
        let seat = piece.seat(plan);
        let there = plan.box_of(seat);
        if !meet(there, whole) {
            continue;
        }
        let same = |s: &Seat| seat.frame == camp && (s.at, s.size) == (seat.at, seat.size);
        if let Some((bit, _)) = shared.iter().find(|(_, s)| same(s)) {
            unit.own &= !(1 << bit);
            continue;
        }
        let mut close = new.iter().filter(|(_, around)| meet(*around, there));
        if close.any(|(own, _)| overlap(&all, [own, piece])) {
            return Err(No::Taken);
        }
    }
    Ok(unit)
}

/// A unit that is built or taken down, and all that hangs together with it, until it is
/// known whether that holds.
pub struct Trial {
    pub unit: Unit,
    /// The plan with the unit in it, and how many seats there were before.
    pub plan: Plan,
    pub first: usize,
    /// What hung together before, and after that.
    was: BTreeSet<Piece>,
    part: Cluster,
    load: Load,
}

impl Trial {
    /// Nothing is built yet.
    pub fn new(plan: &Plan, standing: &Cluster, camp: u16, unit: Unit) -> Result<Self, No> {
        let unit = fit(plan, &standing.pieces, camp, unit)?;
        let (mut plan, first) = (plan.clone(), plan.seats.len());
        add(&mut plan, camp, &unit);
        let new = first as u16..plan.seats.len() as u16;
        let mut all = standing.clone();
        all.add(&plan, new.clone().map(|seat| plan.whole(seat)));
        let part = all.take(|p| new.contains(&p.seat));
        let was = part.pieces.iter().copied();
        Self {
            unit,
            plan,
            first,
            was: was.filter(|p| !new.contains(&p.seat)).collect(),
            part,
            load: Load::default(),
        }
        .hangs()
    }

    /// Without what stands in some seats of a unit.
    pub fn without(
        plan: &Plan,
        standing: &Cluster,
        unit: Unit,
        gone: &BTreeSet<u16>,
    ) -> Result<Self, No> {
        let mut part = standing.clone().take(|p| gone.contains(&p.seat));
        let was = part.pieces.iter().copied().collect();
        part.drop(|p| gone.contains(&p.seat));
        Self {
            unit,
            plan: plan.clone(),
            first: plan.seats.len(),
            was,
            part,
            load: Load::default(),
        }
        .hangs()
    }

    /// Whether all of it has a way to the ground.
    fn hangs(self) -> Result<Self, No> {
        match self.part.clone().shed(true).is_empty() {
            true => Ok(self),
            false => Err(No::Loose),
        }
    }

    /// Look for the balance a while: whether it is found. Ask again until it is.
    pub fn holds(&mut self) -> Result<bool, No> {
        match self.load.bears(&self.plan, &mut self.part) {
            Some(false) => Err(No::Weak),
            found => Ok(found.is_some()),
        }
    }

    /// Do it among what stands, where nothing has changed since. This is the plan now.
    pub fn build(self, standing: &mut Cluster) -> Plan {
        standing.take(|p| self.was.contains(p));
        standing.put(self.part);
        self.plan
    }
}

/// Two things are in one place if they are that deep in each other (m).
const DEEP: f32 = 2e-3;

/// Whether two boxes are.
pub(super) fn meet([a, b]: [V3; 2], [c, d]: [V3; 2]) -> bool {
    (0..3).all(|k| b[k].min(d[k]) - a[k].max(c[k]) > DEEP)
}

/// Whether one of two pieces, whose boxes meet, is in the other one. Across lattices only the middles of
/// their voxels are looked at.
pub(super) fn overlap(plan: &Plan, both: [&Piece; 2]) -> bool {
    let [s, t] = both.map(|p| p.seat(plan));
    if s.frame == t.frame && s.form.is_box() && t.form.is_box() {
        return meet(both[0].bounds(plan), both[1].bounds(plan));
    }
    let within = |a: &Piece, b: &Piece| {
        let (on, other) = (plan.frame(a), plan.frame(b));
        let seat = b.seat(plan);
        a.cells.iter().any(|i| {
            let at = other.find(on.place(a.seat(plan).middle(i)));
            seat.find(at).is_some_and(|i| b.cells.has(i))
        })
    };
    within(both[0], both[1]) || within(both[1], both[0])
}

fn post(side: &Wall, a: i16) -> Seat {
    side.seat([a - HALF, -HALF, 0], [SIX, SIX, HIGH], Oak)
        .paint(SQUARED)
}

/// Steps up to the platform at the far side of a bay, which they do not touch: it sinks
/// with what is on it.
fn flight(side: &Wall, count: i16, high: i16, going: i16) -> Vec<Seat> {
    const END: i16 = BAY - HALF - 2;
    const WIDE: [i16; 2] = [700, 1040];
    let [from, wide] = WIDE;
    let up = |i: i16| (i32::from(i) * i32::from(high) / i32::from(count)) as i16;
    let mut out = Vec::new();
    for i in 1..count {
        let d = END - (count - i) * going;
        let under = up(i) - TWO;
        // The next riser stands on its tread.
        let far = (d + going + BOARD).min(END);
        for a in [from, from + wide - TWO] {
            out.push(side.seat([a, d + BOARD, 0], [TWO, far - d - BOARD, under], Pine));
        }
        let riser = [from, d, up(i - 1)];
        out.push(side.seat(riser, [wide, BOARD, under - up(i - 1)], Pine));
        let tread = [from - 20, d - 22, under];
        out.push(side.seat(tread, [wide + 40, far - d + 22, TWO], Pine));
    }
    out
}

/// What is open in a wall: as wide as four of its boards.
const DOOR: Sheet = [[690, 0], [1610, 2100]];
const WINDOW: Sheet = [[690, 900], [1610, 2000]];

/// Between two posts, with a hole that has glass in it or not.
fn wall(side: &Wall, hole: Option<(Sheet, bool)>) -> Vec<Seat> {
    let long = BAY - SIX;
    let [x, y] = side.place(HALF, 0);
    let side = Wall {
        corner: [x, y],
        ..*side
    };
    let [x, y] = side.place(0, STUDS);
    let studs = Wall {
        corner: [x, y],
        long,
        deep: FOUR,
        ..side
    };
    let holes: Vec<Sheet> = hole.iter().map(|(hole, _)| *hole).collect();
    let openings: Vec<_> = hole
        .iter()
        .map(|&([[a, low], [b, high]], glass)| Opening {
            along: [a, b],
            up: [low, high],
            lights: glass.then_some([2, 2]),
        })
        .collect();
    let mut out = Vec::new();
    // Plates, and studs between them.
    let level = |a: [i16; 2], z| studs.seat([a[0], 0, z], [a[1] - a[0], FOUR, TWO], Pine);
    let foot = around([[0, 0], [long, TWO]], &holes);
    out.extend(foot.iter().map(|[lo, hi]| level([lo[0], hi[0]], 0)));
    // The platform sinks a little more than the posts, and they give way to that.
    let plate = |i| level([0, long], COVER[1] - i * TWO).paint(DECKING);
    out.extend([2, 1].map(plate));
    let top = |_| COVER[1] - 2 * TWO;
    out.extend(carpentry::studs(
        &studs,
        [0, long],
        TWO,
        top,
        &[],
        &openings,
        1,
    ));
    let mut lay = |sheet, d, thick, material| {
        let left = around(sheet, &holes).into_iter();
        out.extend(left.map(|s| upright(&side, s, d, thick, material).paint(DECKING)));
    };
    let [low, high] = COVER;
    for [a, wide] in parts([0, long], 2) {
        lay([[a, low], [a + wide, high]], SHEETS, SHEET, Plywood);
    }
    for [a, wide] in parts([0, long], ROW) {
        lay([[a, low], [a + wide, high]], BOARDS, BOARD, Pine);
    }
    // Battens over their joints, and trim around the hole.
    let clear: Vec<_> = openings.iter().map(|o| o.grown(TRIM, TRIM)).collect();
    let batten = |s| upright(&side, s, -HALF, BOARD, Pine).paint(DECKING);
    for i in 1..ROW {
        let a = i * (long / ROW) - BATTEN / 2;
        let left = around([[a, low], [a + BATTEN, high]], &clear);
        out.extend(left.into_iter().map(batten));
    }
    for o in &openings {
        let ([a, b], [low, high]) = (o.along, o.up);
        out.extend([a - TRIM, b].map(|a| batten([[a, low], [a + TRIM, high]])));
        out.push(batten([[a - TRIM, high], [b + TRIM, high + TRIM]]));
        if let Some(lights) = o.lights {
            let sash = joinery::sash(&studs, [a, b], [low, high], 25, lights);
            out.extend(sash.into_iter().map(|s| match s.material {
                Glass => s.paint(UNLIT),
                _ => s,
            }));
        }
    }
    out
}

/// The lattice of the rafters over a side: along it, up the slope, and out of it.
fn slope(side: &Wall) -> Frame {
    Frame {
        at: [0., 0., 1e-3 * f32::from(EAVE)],
        turn: about(0, PITCH),
    }
    .on(&side.frame())
}

/// How far up the slope something is that is so far in.
fn up(deep: i16) -> i16 {
    (i32::from(deep) * 5 / 4) as i16
}

/// On the lattice of the slope: where the purlins lie, and the sheets on them.
const PURLIN: i16 = SIX;
const TIN: i16 = PURLIN + TWO;
const TOP: i16 = TIN + steel::WAVE;

/// A beam on the lower side, a ridge on two struts at the upper side, rafters
/// between them, purlins, and sheets. Ties keep the rafters from pushing the
/// walls apart.
fn roof(side: &Wall) -> (Vec<Seat>, Vec<(Frame, Vec<Seat>)>) {
    let put = |at, size| side.seat(at, size, Pine);
    let beam = |at, size| side.seat(at, size, Oak);
    // As high as the upper edges of the rafters where they meet it.
    let (ridge, tall) = (BAY - TWO, 184);
    let top = EAVE + up(SIX) + ridge / 4 * 3;
    let mut own = vec![
        beam([0, STUDS, 0], [BAY, FOUR, FOUR]).paint(SQUARED),
        beam([0, BAY - FOUR, 0], [BAY, FOUR, FOUR]).paint(SQUARED),
        put([0, ridge, top - tall], [BAY, TWO, tall]),
    ];
    let strut = top - tall - FOUR;
    own.extend([0, BAY - FOUR].map(|a| put([a, ridge, FOUR], [FOUR, TWO, strut])));
    let rafters = (0..5).map(|i| i * (BAY - TWO) / 4);
    let between = rafters.clone().take(4).map(|a| a + BAY / 8 - SIX / 2);
    own.extend(between.map(|a| beam([a, STUDS, FOUR], [SIX, BAY - STUDS, TWO])));
    let on = slope(side);
    let end = up(BAY);
    let mut leaning: Vec<_> = rafters
        .map(|a| Seat::new([a, -TAIL, 0], [TWO, TAIL + end, SIX], Pine).paint(DECKING))
        .collect();
    // The last ones are as far up as they can be without a gap at the ridge.
    let last = end + SIX * 3 / 4 - FOUR;
    leaning.extend((0..5).map(|i| {
        let y = -TAIL + (last + TAIL) / 4 * i;
        Seat::new([0, y, PURLIN], [BAY, FOUR, TWO], Pine).paint(DECKING)
    }));
    // Their lattice has its first axis out of the roof and its last one up.
    let turned = Frame {
        at: [0., 0., 1e-3 * f32::from(TIN)],
        turn: facing([1., 0., 0.], [0., 1., 0.]),
    };
    let (foot, head) = (-TAIL - 60, end + TOP * 3 / 4);
    let tin = parts([0, BAY], 4).map(|[a, wide]| steel::sheet([0, a, foot], [wide, head - foot]));
    (own, vec![(on, leaning), (turned.on(&on), tin.collect())])
}

/// Boards below the left or the right end of a roof, on studs that are nailed
/// to its last rafter, and the trim that covers its edge.
fn gable(side: &Wall, left: bool) -> Vec<(Frame, Vec<Seat>)> {
    let turn = (side.turn + if left { 3 } else { 1 }) % 4;
    let corner = if left {
        side.place(0, BAY)
    } else {
        side.place(BAY, 0)
    };
    let wall = Wall {
        up: side.up,
        ..Wall::new(corner, turn, BAY, 0)
    };
    let top = |a: i16| {
        let deep = if left { BAY - a } else { a };
        f32::from(EAVE) + 1.25 * f32::from(TIN) + 0.75 * f32::from(deep)
    };
    let board = |[a, wide]: [i16; 2], d, thick, foot: i16| {
        let ends = [a, a + wide].map(|a| top(a) - f32::from(foot));
        let high = ends[0].max(ends[1]);
        let seat = Seat::new([a, d, foot], [wide, thick, high as i16], Pine);
        seat.form(Form::Slope(ends.map(|v| v / high)))
    };
    const BACK: i16 = -STUDS;
    let mut own = vec![Seat::new([0, STUDS, 0], [BAY, BACK, TWO], Pine)];
    for i in 0..5 {
        own.push(board([i * (BAY - FOUR) / 4, FOUR], STUDS, BACK, TWO));
    }
    let long = BAY - SIX;
    own.extend(parts([HALF, BAY - HALF], ROW).map(|part| board(part, BOARDS, BOARD, 0)));
    own.extend([[0, HALF], [BAY - HALF, HALF]].map(|part| board(part, BOARDS, BOARD, 0)));
    for i in 0..=ROW {
        let a = HALF + i * (long / ROW) - BATTEN / 2;
        own.push(board([a, BATTEN], -HALF, BOARD, 0));
    }
    // It hides the ends of the purlins and the edge of the tin, which would carry it if they
    // touched.
    const CLEAR: i16 = 2;
    let (foot, end) = (-TAIL - 60, up(BAY));
    let out_at = |from: i16, wide: i16| if left { -from - wide } else { BAY + from };
    let trim = vec![
        Seat::new(
            [out_at(HALF, TWO), foot, TOP - 184],
            [TWO, end + (TOP - 184) * 3 / 4 - foot, 184],
            Pine,
        ),
        Seat::new(
            [out_at(CLEAR, HALF - CLEAR), foot, TIN],
            [HALF - CLEAR, end + TIN * 3 / 4 - foot, BOARD],
            Pine,
        ),
    ];
    vec![(wall.frame(), own), (slope(side), trim)]
}
