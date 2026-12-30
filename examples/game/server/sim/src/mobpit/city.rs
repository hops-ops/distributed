//! City blocks share the room lattice only at their boundaries. The streets,
//! shops and gallery are ordinary walkable space, including during a handoff.
use super::{drainage, grid, ruin, upland, GameRecord};
use std::cell::Cell;

mod rubble;

type Room = (i32, i32);
type Cached = Option<(u32, Room, bool)>;
thread_local! {
    static DISTRICT: Cell<Cached> = const { Cell::new(None) };
}

/// A candidate every 80 rooms. Test the entire district before reserving any
/// of it so a coastline or mountain never cuts a street in two. This survey
/// precedes drainage and building placement and must not depend on either.
pub fn block(seed: u32, room: Room) -> Option<Room> {
    let offset = |v: i32| v.rem_euclid(80) - 20;
    let local = (offset(room.0), offset(room.1));
    if local.0.abs().max(local.1.abs()) > 2 {
        return None;
    }
    let hub = (room.0 - local.0, room.1 - local.1);
    if hub.0.abs().max(hub.1.abs()) < 40 {
        return None;
    }
    DISTRICT.with(|cache| {
        if let Some((s, r, built)) = cache.get() {
            if (s, r) == (seed, hub) {
                return built.then_some(local);
            }
        }
        let built = (-2..=2).all(|i| {
            (-2..=2).all(|j| {
                let at = (hub.0 + i, hub.1 + j);
                upland::upland(seed, at).level() && drainage::survey(seed, at, 0., 0.).sea < 0.6
            })
        });
        cache.set(Some((seed, hub, built)));
        built.then_some(local)
    })
}

/// The old mason's yard occupies the southwest corner of the market.
pub(super) fn cottage(local: Room) -> Option<ruin::Site> {
    (local == (0, 0)).then_some(ruin::Site {
        what: distributed_game_world::masonry::Building::Cottage,
        at: [-10., -10.],
        turn: 2,
    })
}

pub const CITY: u8 = 7;
pub const STOREY: f32 = 3.12;
pub const DOOR: f32 = 1.12;
pub const WALL: f32 = 0.28;
pub const JOIST: f32 = 0.2;
pub const GALLERY: f32 = 2.52;
pub const LANDING: f32 = 3.45;
const RUN: f32 = 0.395;
const STEPS: usize = 12;

// A storey has up to six bays per elevation and eight interior members.
// Keep the order stable, including across style and furniture variations.
const FLIGHT: u8 = 24;
const DECK: u8 = 25;
const LOFT: u8 = 26;
const STOCK: u8 = 27;
const TABLE: u8 = 28;
const SCREEN: u8 = 29;
const DISPLAY: u8 = 30;
const COLLAPSED: u8 = 31;
const STOREYS: usize = 8;
const LOTS: usize = 8;
const MEMBERS: usize = 32;

// The eighth lot only exists outside the market, where the height limit
// is six storeys. Its two spare rows hold the district street furniture
// and door leaves in the existing damage record, including old saves.
const STREET: u16 = ((LOTS * STOREYS - 2) * MEMBERS) as u16;
const ENTRY: u16 = STREET + 32;

/// Damage is two bits per structural member. An intact room sends no bytes,
/// a completely ruined one at most 512. Decoding never indexes untrusted data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage(Vec<u8>);

impl Damage {
    pub fn read(bytes: &[u8]) -> Self {
        Self(bytes[..bytes.len().min(LOTS * STOREYS * MEMBERS / 4)].to_vec())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Fixtures and door leaves have their own articulated draw. Ignore
    /// the zero padding up to their reserved slots when comparing walls.
    pub fn same_structure(&self, other: &Self) -> bool {
        fn walls(bytes: &[u8]) -> &[u8] {
            let prefix = &bytes[..bytes.len().min(usize::from(STREET) / 4)];
            &prefix[..prefix.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)]
        }
        let heaps = |damage: &Self| {
            let start = usize::from(rubble::PILES) / 4;
            let mut bytes = [0_u8; LOTS / 2];
            if let Some(piles) = damage.0.get(start..) {
                bytes[..piles.len()].copy_from_slice(piles);
            }
            bytes
        };
        walls(&self.0) == walls(&other.0) && heaps(self) == heaps(other)
    }

    pub fn grade(&self, member: u16) -> u8 {
        let i = member as usize;
        (self.0.get(i / 4).copied().unwrap_or(0) >> (2 * (i % 4))) & 3
    }

    pub fn stands(&self, member: u16) -> bool {
        self.grade(member) < 3
    }

    /// Two adjacent grades encode the angle in fifteen directions. Zero
    /// is still standing. A restart retains the direction of the fall.
    pub fn fallen(&self, index: usize) -> Option<f32> {
        let m = STREET + index as u16 * 2;
        let code = self.grade(m) | (self.grade(m + 1) << 2);
        if code == 0 {
            None
        } else {
            Some((code - 1) as f32 * std::f32::consts::TAU / 15.)
        }
    }

    pub fn topple(&mut self, buildings: &[Building], index: usize, direction: [f32; 2]) -> bool {
        if index >= super::street::FITTINGS.len() || self.fallen(index).is_some() {
            return false;
        }
        let (_, x, y, r, height) = super::street::FITTINGS[index];
        let angle = libm::atan2f(direction[1], direction[0]);
        let step = std::f32::consts::TAU / 15.;
        let nearest = ((angle / step).round() as i32).rem_euclid(15);
        // A long post can land across the road or slide along a shop
        // front. Deflect it towards the closest clear bearing instead of
        // letting the shaft disappear through the side of a building.
        let mut best = f32::NEG_INFINITY;
        let mut code = nearest as u8 + 1;
        for bearing in 0..15 {
            let yaw = bearing as f32 * step;
            let (dx, dy) = (libm::cosf(yaw), libm::sinf(yaw));
            let clear = (1..=24).all(|sample| {
                let d = (height + 0.1) * sample as f32 / 24.;
                let (px, py) = (x + d * dx, y + d * dy);
                px.abs().max(py.abs()) < 19.78
                    && buildings.iter().all(|b| {
                        let [a, c] = b.local(px, py);
                        a.abs() > b.width + r + 0.14 || c.abs() > b.depth + r + 0.14
                    })
            });
            if clear {
                let score = libm::cosf(yaw - angle);
                if score > best {
                    code = bearing as u8 + 1;
                    best = score;
                }
            }
        }
        let m = STREET + index as u16 * 2;
        self.mark(m, code & 3);
        self.mark(m + 1, code >> 2);
        true
    }

    fn mark(&mut self, member: u16, grade: u8) {
        let i = member as usize;
        let shift = 2 * (i % 4);
        if i / 4 >= self.0.len() {
            self.0.resize(i / 4 + 1, 0);
        }
        let byte = &mut self.0[i / 4];
        *byte = (*byte & !(3 << shift)) | (grade << shift);
    }

    /// Find the solid actually hit. The server supplies the terminal point
    /// of a ray or a swept strike, never a member number from the client.
    /// The least force is that of a bullet.
    pub fn strike(&mut self, buildings: &[Building], at: [f32; 3], force: u8) -> bool {
        let [x, y, z] = at;
        if !buildings.is_empty() {
            for (i, (_, a, b, r, h)) in super::street::FITTINGS.into_iter().enumerate() {
                if force > 0
                    && z <= h + 0.03
                    && (x - a).hypot(y - b) <= r + 0.04
                    && self.topple(buildings, i, [a - x, b - y])
                {
                    return true;
                }
            }
        }
        for &b in buildings {
            let [x, y] = b.local(x, y);
            if x.abs() > b.width + 0.78 || y.abs() > b.depth + 1.06 || z > b.roof() + 0.03 {
                continue;
            }
            let mut hit = None;
            if x.abs() < DOOR
                && (y.abs() - b.depth + 0.5 * WALL).abs() < 0.5 * WALL + 0.03
                && z < 2.58
            {
                let door = b.door_id(y > 0.);
                if self.stands(door) && self.stands(b.lintel(y > 0.)) {
                    self.mark(door, (self.grade(door) + force.clamp(1, 3)).min(3));
                    return true;
                }
            }
            let mut nearest = 0.025;
            let mut consider = |p: CitySolid| {
                let dist = (p.x0 - x)
                    .max(x - p.x1)
                    .max(p.y0 - y)
                    .max(y - p.y1)
                    .max(p.base - z)
                    .max(z - p.top);
                if dist < nearest && self.stands(p.member) {
                    hit = Some(p.member);
                    nearest = dist;
                }
            };
            b.parts(|_, p| consider(p));
            b.debris(self, &mut consider);
            let Some(id) = hit else { continue };
            if id >= rubble::PILES {
                self.mark(id, self.grade(id).saturating_add(force.max(1)).min(3));
                return true;
            }
            self.batter(b, id, force);
            return true;
        }
        false
    }

    /// What a blow does to the part that it lands on.
    fn batter(&mut self, b: Building, id: u16, force: u8) {
        let level = level(id);
        let slot = (id % MEMBERS as u16) as u8;
        // Thick joists take three direct blows even from a laser.
        let hit = if slot == DECK { force.min(1) } else { force };
        // Bullets only crack what bears weight.
        let most = if slot <= LOFT && force == 0 { 2 } else { 3 };
        let grade = self.grade(id).saturating_add(hit.max(1)).min(most);
        self.mark(id, grade);
        if grade < 3 {
            return;
        }
        // The stringers need both landings. The gallery is also the
        // bottom landing for the first full flight in the guild hall.
        if slot == DECK || slot == LOFT {
            self.mark(b.id(level, FLIGHT), 3);
        }
        // The deck ties the walls together. Once the joists go, or
        // too little bearing wall is left, the stack it carried falls.
        if slot == DECK || (slot < FLIGHT && !b.supported(self, level)) {
            let first = if slot == DECK { level + 1 } else { level };
            // A new collapse can bury previously cleared rubble.
            if first <= b.floors && b.standing(self, first) {
                for pile in b.piles() {
                    if self.grade(pile) != 0 {
                        self.mark(pile, 0);
                    }
                }
            }
            for storey in first..=b.floors {
                for part in 0..MEMBERS as u8 {
                    self.mark(b.id(storey, part), 3);
                }
            }
        }
    }
}

impl Damage {
    /// Something large goes off. Everything so close to it takes a direct hit.
    pub fn blast(&mut self, buildings: &[Building], at: [f32; 3], radius: f32) -> bool {
        let mut hit = false;
        if !buildings.is_empty() {
            for (i, (_, a, b, r, h)) in super::street::FITTINGS.into_iter().enumerate() {
                let push = [a - at[0], b - at[1]];
                if push[0].hypot(push[1]) < radius + r && at[2] < h {
                    hit |= self.topple(buildings, i, push);
                }
            }
        }
        for &b in buildings {
            let mut near = Vec::new();
            b.parts(|_, p| {
                let p = b.world(p);
                let on = [
                    at[0].clamp(p.x0, p.x1),
                    at[1].clamp(p.y0, p.y1),
                    at[2].clamp(p.base, p.top),
                ];
                let far = (0..3).map(|k| (on[k] - at[k]).powi(2)).sum::<f32>();
                if far < radius * radius {
                    near.push(p.member);
                }
            });
            for rear in [false, true] {
                let [x, y] = b.entrance(rear);
                if (x - at[0]).hypot(y - at[1]).hypot(at[2] - 1.) < radius {
                    near.push(b.door_id(rear));
                }
            }
            for id in near {
                // What one part carried can be gone already.
                if self.stands(id) {
                    if id >= ENTRY {
                        self.mark(id, 3);
                    } else {
                        self.batter(b, id, 3);
                    }
                    hit = true;
                }
            }
        }
        hit
    }
}

pub fn level(member: u16) -> u8 {
    (member as usize / MEMBERS % STOREYS) as u8
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trade {
    Hall,
    Books,
    Cloth,
    Inn,
}

/// Local coordinates run from the frontage (-depth) to the lane (+depth).
/// Width and depth are half extents. Floors counts the levels above the shop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Building {
    pub center: [f32; 2],
    pub turn: u8,
    pub width: f32,
    pub depth: f32,
    pub floors: u8,
    pub trade: Trade,
    pub key: u32,
    pub lot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct CitySolid {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub base: f32,
    pub top: f32,
    /// Several boxes can form one member, e.g. the steps of a flight.
    pub member: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Wall { side: u8, door: bool },
    Counter,
    Shelves,
    Stair,
    Gallery,
    Rail,
    Deck,
    Partition,
    StreetTree,
    Goods,
    Settle,
}

/// Successive flights share a well but leave both landings free. The
/// gallery turns the route in the hall so that it crosses the whole room.
#[derive(Debug, Clone, Copy)]
pub struct Flight {
    pub x0: f32,
    pub x1: f32,
    pub start: f32,
    pub end: f32,
    pub base: f32,
    pub top: f32,
    pub steps: usize,
}

impl Flight {
    pub fn center(self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }

    pub fn tread(self, i: usize) -> [f32; 2] {
        let t = i as f32 / self.steps as f32;
        [
            self.start + t * (self.end - self.start),
            self.base + t * (self.top - self.base),
        ]
    }
}

impl Building {
    /// Both leaves share the door's joinery. A lost lintel also removes them.
    pub fn door_id(self, rear: bool) -> u16 {
        ENTRY + self.lot as u16 * 2 + rear as u16
    }

    pub fn lintel(self, rear: bool) -> u16 {
        let bays = ((self.width - DOOR) / 2.3).round().clamp(1., 2.) as u8;
        self.id(0, if rear { 12 + bays } else { bays })
    }

    pub fn entrance(self, rear: bool) -> [f32; 2] {
        self.point(0., (self.depth - WALL * 0.5) * if rear { 1. } else { -1. })
    }

    pub fn point(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b] = match self.turn {
            0 => [x, y],
            1 => [-y, x],
            2 => [-x, -y],
            _ => [y, -x],
        };
        [self.center[0] + a, self.center[1] + b]
    }

    pub fn local(self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x - self.center[0], y - self.center[1]);
        match self.turn {
            0 => [x, y],
            1 => [y, -x],
            2 => [-x, -y],
            _ => [-y, x],
        }
    }

    pub fn world(self, p: CitySolid) -> CitySolid {
        let [x, y] = self.point(p.x0, p.y0);
        let [u, v] = self.point(p.x1, p.y1);
        CitySolid {
            x0: x.min(u),
            x1: x.max(u),
            y0: y.min(v),
            y1: y.max(v),
            ..p
        }
    }

    fn id(self, level: u8, member: u8) -> u16 {
        ((self.lot as usize * STOREYS + level as usize) * MEMBERS + member as usize) as u16
    }

    pub fn floor(self, level: u8) -> f32 {
        level as f32 * STOREY
            + if self.trade == Trade::Hall && level > 0 {
                GALLERY
            } else {
                0.
            }
    }

    pub fn roof(self) -> f32 {
        self.floor(self.floors + 1)
    }

    pub fn standing(self, damage: &Damage, level: u8) -> bool {
        damage.stands(self.id(level, COLLAPSED))
    }

    pub fn covered(self, damage: &Damage, level: u8) -> bool {
        damage.stands(self.id(level, DECK))
    }

    pub fn stair(self, level: u8) -> Flight {
        let length = STEPS as f32 * RUN;
        let w = self.width - WALL;
        let (x0, x1, start, end) = if self.trade == Trade::Hall {
            (w - 1.68, w, LANDING, LANDING - length)
        } else {
            (-w, -w + 1.32, -length * 0.5, length * 0.5)
        };
        Flight {
            x0,
            x1,
            start,
            end,
            base: self.floor(level + 1) - STOREY,
            top: self.floor(level + 1),
            steps: STEPS,
        }
    }

    pub fn gallery_stair(self) -> Flight {
        Flight {
            x0: -self.width + WALL,
            x1: -self.width + 2.25,
            start: LANDING - 9. * 0.48,
            end: LANDING,
            base: 0.,
            top: GALLERY,
            steps: 9,
        }
    }

    fn supported(self, damage: &Damage, storey: u8) -> bool {
        let mut span = 0.;
        let mut standing = 0.;
        self.walls(storey, |_, p| {
            let width = (p.x1 - p.x0).max(p.y1 - p.y0);
            if p.base == self.floor(storey) {
                span += width;
                if damage.stands(p.member) {
                    standing += width;
                }
            }
        });
        // The ground storey of a tall block needs more bearing area.
        standing > span * (0.51 + 0.027 * f32::from(self.floors - storey))
    }

    /// Each side is split into independently breakable bays. A door is a
    /// lintel over air, not a portal. The other three sides share its datum.
    fn walls(self, level: u8, mut emit: impl FnMut(Part, CitySolid)) {
        let (w, d) = (self.width, self.depth);
        for side in 0..4 {
            let (long, short) = if side % 2 == 0 { (w, d) } else { (d - WALL, w) };
            let mut index = 0;
            let mut panel = |a: f32, b: f32, door: bool| {
                let (x0, y0, x1, y1) = match side {
                    0 => (a, -short, b, -short + WALL),
                    1 => (short - WALL, a, short, b),
                    2 => (-b, short - WALL, -a, short),
                    _ => (-short, -b, -short + WALL, -a),
                };
                let member = self.id(level, side * 6 + index);
                index += 1;
                emit(
                    Part::Wall { side, door },
                    CitySolid {
                        x0,
                        y0,
                        x1,
                        y1,
                        member,
                        base: self.floor(level) + if door { 2.58 } else { 0. },
                        top: self.floor(level + 1) - JOIST,
                    },
                );
            };
            if side % 2 == 0 && level == 0 {
                let n = ((long - DOOR) / 2.3).round().clamp(1., 2.) as u8;
                let dx = (long - DOOR) / f32::from(n);
                for i in 0..n {
                    let a = -long + dx * f32::from(i);
                    panel(a, a + dx, false);
                }
                panel(-DOOR, DOOR, true);
                for i in 0..n {
                    let a = DOOR + dx * f32::from(i);
                    panel(a, a + dx, false);
                }
            } else {
                let n = (long * 2. / 2.32).round().clamp(2., 6.) as u8;
                let dx = 2. * long / f32::from(n);
                for i in 0..n {
                    let a = -long + dx * f32::from(i);
                    panel(a, a + dx, false);
                }
            }
        }
    }

    /// Emit in building-local space so the renderer and the authority use
    /// exactly the same stair cuts, headers, rooms and breakable members.
    pub fn parts(self, mut emit: impl FnMut(Part, CitySolid)) {
        let (w, d) = (self.width, self.depth);
        let hall = self.trade == Trade::Hall;
        for level in 0..=self.floors {
            self.walls(level, &mut emit);
            let z = self.floor(level);
            let top = self.floor(level + 1);
            let mut put = |part, slot, x0, y0, x1, y1, base, top| {
                emit(
                    part,
                    CitySolid {
                        x0,
                        y0,
                        x1,
                        y1,
                        base,
                        top,
                        member: self.id(level, slot),
                    },
                );
            };
            if level == 0 {
                // Keep the whole centre of the street, approaches to both
                // doors and the small gap between paired shops clear.
                let along = self.local(0., 0.)[0];
                let side = -along.signum();
                if hall || (along.abs() > 10. && !(self.key >> 19).is_multiple_of(3)) {
                    let x = side * (w + 0.47);
                    put(
                        Part::StreetTree,
                        DISPLAY,
                        x - 0.196,
                        -d - 0.94,
                        x + 0.196,
                        -d - 0.548,
                        0.,
                        3.32,
                    );
                } else if self.key & 0x4000 != 0 || self.trade == Trade::Inn {
                    let x = side * (w - 0.693);
                    put(
                        Part::Goods,
                        DISPLAY,
                        x - 0.491,
                        -d - 0.986,
                        x + 0.491,
                        -d - 0.267,
                        0.,
                        0.925,
                    );
                }
            }
            let mut steps = |f: Flight, slot| {
                for i in 0..f.steps {
                    let [y, _] = f.tread(i);
                    let [end, h] = f.tread(i + 1);
                    put(
                        Part::Stair,
                        slot,
                        f.x0,
                        y.min(end),
                        f.x1,
                        y.max(end),
                        (h - 0.42).max(f.base),
                        h,
                    );
                }
            };
            if hall && level == 0 {
                steps(self.gallery_stair(), LOFT);
            }
            let stair = self.stair(level);
            if level < self.floors {
                steps(stair, FLIGHT);
                let (a, b) = (stair.start.min(stair.end), stair.start.max(stair.end));
                let (x0, x1) = if hall { (-w, stair.x0) } else { (stair.x1, w) };
                let (left, right) = if hall { (stair.x0, w) } else { (-w, stair.x1) };
                for (l, front, r, back) in
                    [(x0, -d, x1, d), (left, -d, right, a), (left, b, right, d)]
                {
                    put(Part::Deck, DECK, l, front, r, back, top - JOIST, top);
                }
                // The rail guards the open side. Both ends stay open so the
                // player can turn at the landing and take the next flight.
                let edge = if hall { stair.x0 } else { stair.x1 };
                put(
                    Part::Rail,
                    FLIGHT,
                    edge - 0.04,
                    a,
                    edge + 0.04,
                    b,
                    top,
                    top + 0.93,
                );
            } else {
                put(Part::Deck, DECK, -w, -d, w, d, top - JOIST, top);
            }
            if hall && level == 0 {
                put(
                    Part::Gallery,
                    LOFT,
                    -w + WALL,
                    LANDING,
                    w - WALL,
                    d - WALL,
                    GALLERY - JOIST,
                    GALLERY,
                );
                put(
                    Part::Rail,
                    LOFT,
                    -w + 2.25,
                    LANDING,
                    stair.x0,
                    LANDING + 0.09,
                    GALLERY,
                    GALLERY + 0.94,
                );
            }
            let side = if hall && level > 0 { -1. } else { 1. };
            let (l, r) = if side > 0. {
                (w - 0.88, w - WALL)
            } else {
                (-w + WALL, -w + 0.88)
            };
            let end = if hall && level == 0 { 2.8 } else { d - 1.05 };
            let start = if level == 0 { -d + 1.05 } else { 0.15 };
            put(Part::Shelves, STOCK, l, start, r, end, z, z + 2.24);
            if hall && level == 0 {
                // A reception desk on the right, across from the short flight.
                put(Part::Counter, TABLE, 2.27, -2.05, 3.09, 0.67, z, z + 1.02);
            } else {
                let mid = side * (w - 1.21);
                let (front, back) = if level == 0 {
                    (-1.52, 1.52)
                } else {
                    (-d + 0.76, -d + 2.85)
                };
                let mid = if level == 0 { side * (w - 1.62) } else { mid };
                put(
                    Part::Counter,
                    TABLE,
                    mid - 0.41,
                    front,
                    mid + 0.41,
                    back,
                    z,
                    z + if level == 0 { 1.02 } else { 0.77 },
                );
            }
            if level > 0 && w > 4. {
                // A partial cross-wall divides the sleeping alcove from the
                // stair. Light reaches the landing through the central gap.
                let (l, r) = if side > 0. {
                    (1.24, w - WALL)
                } else {
                    (-w + WALL, -1.24)
                };
                put(Part::Partition, SCREEN, l, -0.1, r, 0.06, z, top - JOIST);
                let (l, r) = if side > 0. {
                    (1.47, 3.19)
                } else {
                    (-3.19, -1.47)
                };
                put(Part::Settle, DISPLAY, l, 0.105, r, 0.755, z, z + 0.96);
            }
        }
    }
}

pub fn buildings(seed: u32, room: Room) -> Vec<Building> {
    let Some((i, j)) = block(seed, room) else {
        return Vec::new();
    };
    let market = (i, j) == (0, 0);
    let mut lots = Vec::with_capacity(8);
    let district = grid::mix(seed, 65112, room.0, room.1);
    for q in 0..4 {
        if market && q == 0 {
            continue;
        }
        let a = if q & 1 == 0 { -1. } else { 1. };
        let b = if q & 2 == 0 { -1. } else { 1. };
        let key = grid::hash32(district ^ q);
        let hall = market && q == 3;
        let across = hall || key & 1 == 0;
        let turn = if across {
            if b > 0. {
                0
            } else {
                2
            }
        } else if a > 0. {
            3
        } else {
            1
        };
        let split = !hall && key % 5 < 3;
        let radius = i.abs().max(j.abs());
        // Narrow neighbouring shops share a building line but vary in depth.
        for n in 0..=u32::from(split) {
            let key = grid::hash32(key ^ n.wrapping_mul(0x9e37_79b9));
            let along = if split { 7.85 + 6.85 * n as f32 } else { 11. };
            let depth = if hall {
                6.
            } else {
                4.08 + 1.77 * grid::unit(key)
            };
            let front = if hall {
                5.
            } else {
                5.1 + 0.94 * grid::unit(grid::hash32(key))
            };
            let center = if across {
                [a * along, b * (front + depth)]
            } else {
                [a * (front + depth), b * along]
            };
            let width = if split {
                2.98
            } else if hall {
                5.85
            } else {
                4.3 + 1.5 * grid::unit(grid::hash32(key ^ 55))
            };
            let floors = if hall {
                6
            } else {
                1 + ((key >> 4) % (7 - 2 * radius as u32)) as u8
            };
            let trade = if hall {
                Trade::Hall
            } else {
                [Trade::Books, Trade::Cloth, Trade::Inn][((key >> 12) % 3) as usize]
            };
            lots.push(Building {
                lot: lots.len() as u8,
                center,
                turn,
                width,
                depth,
                floors,
                trade,
                key,
            });
        }
    }
    lots
}

/// North-up plans for the local map. Only the browser doing a city survey
/// needs these. No floor plan or route data travels on the network.
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct CityDirectory {
    pub lots: Vec<CityLot>,
}

#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct CityLot {
    pub name: String,
    pub bounds: CitySolid,
    pub stairs: Vec<CityStair>,
}

#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct CityStair {
    /// Number on the destination rail. Zero is the gallery.
    pub floor: u8,
    pub base: f32,
    pub top: f32,
    pub from_x: f32,
    pub from_y: f32,
    pub to_x: f32,
    pub to_y: f32,
    pub member: u16,
    /// A broken flight can leave the floor it reached standing.
    pub landing: u16,
}

#[distributed_game::game_pure(CityDirectoryFn)]
pub fn city_directory(ctx: &super::PitRoomContext) -> CityDirectory {
    let lots = buildings(ctx.seed, (ctx.x, ctx.y))
        .into_iter()
        .map(|b| {
            let bounds = b.world(CitySolid {
                x0: -b.width,
                x1: b.width,
                y0: -b.depth,
                y1: b.depth,
                base: 0.,
                top: b.roof(),
                member: b.id(0, COLLAPSED),
            });
            let name = match b.trade {
                Trade::Hall => "Guild Hall",
                Trade::Books => "Bookshop",
                Trade::Cloth => "Cloth Merchant",
                Trade::Inn => "Inn",
            }
            .to_owned();
            let mut stairs = Vec::new();
            let mut add = |s: Flight, floor, member, landing| {
                let [from_x, from_y] = b.point(s.center(), s.start);
                let [to_x, to_y] = b.point(s.center(), s.end);
                stairs.push(CityStair {
                    floor,
                    base: s.base,
                    top: s.top,
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                    member,
                    landing,
                });
            };
            if b.trade == Trade::Hall {
                let loft = b.id(0, LOFT);
                add(b.gallery_stair(), 0, loft, loft);
            }
            for level in 0..b.floors {
                add(
                    b.stair(level),
                    level + 1,
                    b.id(level, FLIGHT),
                    b.id(level, DECK),
                );
            }
            CityLot {
                name,
                bounds,
                stairs,
            }
        })
        .collect();
    CityDirectory { lots }
}

pub(super) fn solids(seed: u32, room: Room) -> Vec<CitySolid> {
    let mut out = Vec::new();
    for building in buildings(seed, room) {
        building.parts(|_, solid| out.push(building.world(solid)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{
        open_sides, pit_room, PitInput, PitRoomContext, PitState, RoomMovement, DEFAULT_SEED,
        DOORWAYS, LAYER_PIECE,
    };
    use distributed_game::collide::Ray;

    const HUB: Room = (20, -60);
    fn context((x, y): Room) -> PitRoomContext {
        PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        }
    }

    /// Where a floor meets a wall both are as close, and both take it.
    #[test]
    fn a_large_charge_hits_each_part_around_it() {
        let buildings = buildings(DEFAULT_SEED, HUB);
        let radius = 40_f32.cbrt();
        let mut walls = 0;
        for at in [[5.15, 6., 2.25], [5.15, 6., 0.1], [-6., -5.5, 0.1]] {
            let mut damage = Damage::default();
            assert!(damage.blast(&buildings, at, radius));
            for b in &buildings {
                b.parts(|_, p| {
                    let p = b.world(p);
                    let off = [(p.x0, p.x1), (p.y0, p.y1), (p.base, p.top)];
                    let far = (0..3)
                        .map(|k| (at[k].clamp(off[k].0, off[k].1) - at[k]).powi(2))
                        .sum::<f32>();
                    if far < radius * radius {
                        let deck = (p.member % MEMBERS as u16) as u8 == DECK;
                        let least = if deck { 1 } else { 3 };
                        assert!(damage.grade(p.member) >= least, "{at:?} {p:?}");
                        walls += usize::from(!deck);
                    }
                });
            }
        }
        assert!(walls > 8);
        assert!(!Damage::default().blast(&buildings, [0., 0., 40.], radius));
        assert!(!Damage::default().blast(&[], [0.; 3], radius));
    }

    #[test]
    fn the_market_utility_pole_lands_along_the_pavement_if_a_wall_is_in_the_way() {
        let buildings = buildings(DEFAULT_SEED, (20, -60));
        for (index, dx) in [(6, 1.), (7, -1.)] {
            let mut damage = Damage::default();
            assert!(damage.topple(&buildings, index, [dx, 0.]));
            assert!(damage.same_structure(&Damage::default()));
            let yaw = Damage::read(damage.bytes()).fallen(index).unwrap();
            let (_, x, y, r, height) = super::super::street::FITTINGS[index];
            for j in 1..=50 {
                let d = height * j as f32 / 50.;
                let (px, py) = (x + d * yaw.cos(), y + d * yaw.sin());
                assert!(
                    buildings.iter().all(|b| {
                        let [a, c] = b.local(px, py);
                        a.abs() >= b.width + r || c.abs() >= b.depth + r
                    }),
                    "pole {index} landed in building at ({px}, {py})"
                );
            }
        }
    }

    #[test]
    fn spare_damage_rows_never_alias_a_member_and_entry_pairs_break_independently() {
        for seed in [DEFAULT_SEED, 3, 7, 26, 333, 1019] {
            for x in 18..=22 {
                for y in -62..=-58 {
                    let lots = buildings(seed, (x, y));
                    let mut damage = Damage::default();
                    for i in 0..super::super::street::FITTINGS.len() {
                        assert!(damage.topple(&lots, i, [1., -2.]));
                    }
                    for &b in &lots {
                        b.parts(|part, p| {
                            assert!(p.member < STREET);
                            assert!(damage.stands(p.member));
                            if let Part::Wall { side, door: true } = part {
                                assert_eq!(b.lintel(side == 2), p.member);
                            }
                        });
                        for rear in [false, true] {
                            assert!(damage.stands(b.door_id(rear)));
                            let [x, y] = b.entrance(rear);
                            assert!(damage.strike(&lots, [x, y, 1.3], 3));
                            assert!(!damage.stands(b.door_id(rear)));
                            assert!(damage.stands(b.lintel(rear)));
                        }
                    }
                    assert_eq!(Damage::read(damage.bytes()), damage);
                }
            }
        }
    }

    #[test]
    fn city_streets_are_dry_connected_and_clear() {
        let mut count = 0;
        for x in -2..=2 {
            for y in -2..=2 {
                let at = (HUB.0 + x, HUB.1 + y);
                let ctx = context(at);
                let layout = pit_room(&ctx);
                assert_eq!(layout.pattern, CITY);
                assert_eq!(layout, pit_room(&ctx));
                let room = RoomMovement::new(ctx);
                assert_eq!(room.ruin().is_some(), at == HUB);
                for (bit, step) in DOORWAYS {
                    let next = (at.0 + step.0, at.1 + step.1);
                    let opposite = DOORWAYS
                        .iter()
                        .find(|(_, d)| *d == (-step.0, -step.1))
                        .unwrap()
                        .0;
                    let open = layout.open & bit != 0;
                    assert_eq!(open, open_sides(ctx.seed, next) & opposite != 0);
                    assert!(open, "city approaches must be open on both sides at {at:?}");
                }
                for p in &layout.city {
                    assert!(p.x0 < p.x1 && p.y0 < p.y1 && p.base < p.top);
                    assert!(p.x1 < -4. || p.x0 > 4.);
                    assert!(p.y1 < -4. || p.y0 > 4.);
                }
                for mob in &layout.mobs {
                    if (mob.x, mob.y) != super::super::BOSS_HOME {
                        assert!(
                            mob.x.abs().min(mob.y.abs()) > 6.,
                            "patrol on the road at {at:?}"
                        );
                    }
                    assert!(!room
                        .ground()
                        .overlaps([mob.x, mob.y], 1., [0.4, 1.6], LAYER_PIECE));
                }
                // A trench in the neighbouring landscape may meet the outer
                // apron, away from the road.
                for i in -20_i32..=20 {
                    for j in -20_i32..=20 {
                        if (x * i == 40 && j.abs() > 2) || (y * j == 40 && i.abs() > 2) {
                            continue;
                        }
                        assert_eq!(
                            room.ground()
                                .terrain()
                                .unwrap()
                                .height_at([i as f32, j as f32])
                                .unwrap_or_else(|| panic!("missing: {at:?} {i} {j}"))
                                .0,
                            0.,
                            "{at:?} {i} {j}"
                        );
                    }
                }
                count += buildings(ctx.seed, at).len();
            }
        }
        assert!((100..200).contains(&count));
    }

    #[test]
    fn entrances_pass_people_and_rays_but_walls_stop_both() {
        for at in [HUB, (21, -60), (19, -61)] {
            let room = RoomMovement::new(context(at));
            for b in buildings(DEFAULT_SEED, at) {
                for (offset, clear) in [(0., true), (1.65, false)] {
                    let [x, y] = b.point(offset, -b.depth - 1.);
                    let [u, v] = b.point(offset, b.depth + 1.);
                    let delta = |v: f32| if v == 0. { 0. } else { v.signum() };
                    let dir = [delta(u - x), delta(v - y)];
                    let ray = Ray::new([x, y, 1.35], [dir[0], dir[1], 0.], 2. * b.depth + 1.5)
                        .mask(LAYER_PIECE);
                    assert_eq!(room.ground().raycast(&ray).is_none(), clear, "{b:?}");
                    let mut s = PitState {
                        x,
                        y,
                        ..PitState::default()
                    };
                    for _ in 0..160 {
                        s = room.step(
                            s,
                            PitInput {
                                mx: (dir[0] * 127.) as i8,
                                my: (dir[1] * 127.) as i8,
                                ..PitInput::default()
                            },
                        );
                        if (s.x - u).hypot(s.y - v) < 0.3 {
                            break;
                        }
                    }
                    let distance = (s.x - x).hypot(s.y - y);
                    assert!(
                        if clear {
                            distance > 2. * b.depth + 1.
                        } else {
                            distance < 1.
                        },
                        "{b:?} {s:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn aiming_before_the_first_damage_report_sees_the_intact_market_cottage() {
        let ctx = context(HUB);
        let room = RoomMovement::new(ctx);
        let aimed = RoomMovement::aimed(ctx);
        let ray = Ray::new([-10., 0., 1.], [0., -1., 0.], 18.).mask(LAYER_PIECE);
        let hit = room.colliders().raycast(&ray).expect("cottage");
        assert_eq!(aimed.ground().raycast(&ray).unwrap().point, hit.point);
    }

    #[test]
    fn hall_gallery_is_walkable_above_the_rear_exit() {
        let room = RoomMovement::new(context(HUB));
        let hall = buildings(DEFAULT_SEED, HUB)
            .into_iter()
            .find(|b| b.trade == Trade::Hall)
            .unwrap();
        let [x, y] = hall.point(-hall.width + 1.25, -2.);
        let mut s = PitState {
            x,
            y,
            ..PitState::default()
        };
        for _ in 0..75 {
            s = room.step(
                s,
                PitInput {
                    my: 127,
                    ..PitInput::default()
                },
            );
            if s.y > hall.center[1] + 4. {
                break;
            }
        }
        assert!((s.z - GALLERY).abs() < 0.01, "{s:?}");
    }

    /// Trace the route a player can actually walk, with no jumps, flight or
    /// teleports. There must be room to turn on the narrowest landing.
    #[test]
    fn every_floor_has_a_continuous_route_up_and_down() {
        let mut count = 0;
        for i in -2..=2 {
            for j in -2..=2 {
                let at = (HUB.0 + i, HUB.1 + j);
                let room = RoomMovement::new(context(at));
                for b in buildings(DEFAULT_SEED, at) {
                    let mut route = vec![(0., -b.depth - 0.75, 0.)];
                    if b.trade == Trade::Hall {
                        let g = b.gallery_stair();
                        route.extend([
                            (0., g.start - 0.62, 0.),
                            (g.center(), g.start - 0.62, 0.),
                            (g.center(), g.end + 0.7, g.top),
                        ]);
                    }
                    for level in 0..b.floors {
                        let f = b.stair(level);
                        let pad = (f.end - f.start).signum() * 0.72;
                        route.extend([
                            (0., f.start - pad, f.base),
                            (f.center(), f.start - pad, f.base),
                            (f.center(), f.end + pad, f.top),
                            (0., f.end + pad, f.top),
                            (0., 0., f.top),
                        ]);
                    }
                    let [x, y] = b.point(0., route[0].1);
                    let mut player = PitState {
                        x,
                        y,
                        ..Default::default()
                    };
                    for &(u, v, height) in route.iter().chain(route.iter().rev()) {
                        let [tx, ty] = b.point(u, v);
                        for _ in 0..95 {
                            let dx = tx - player.x;
                            let dy = ty - player.y;
                            let d = dx.hypot(dy);
                            if d < 0.11 {
                                break;
                            }
                            let axis = |delta: f32| (127. * delta / d) as i8;
                            player = room.step(
                                player,
                                PitInput {
                                    mx: axis(dx),
                                    my: axis(dy),
                                    ..Default::default()
                                },
                            );
                        }
                        assert!((tx-player.x).hypot(ty-player.y)<0.15 && (player.z-height).abs()<0.02,
                            "room {at:?} {b:?}: aiming for {u},{v},{height} stopped at {:?} height {}",b.local(player.x,player.y),player.z);
                    }
                    count += 1;
                }
            }
        }
        assert_eq!(count, 153);
    }

    #[test]
    fn broken_masonry_supports_a_walker_stops_a_shot_and_can_be_cleared() {
        let buildings = buildings(DEFAULT_SEED, HUB);
        let b = *buildings.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let mut room = RoomMovement::new(context(HUB));
        let mut damage = Damage::default();
        let [x, y] = b.center;
        for _ in 0..3 {
            assert!(damage.strike(&buildings, [x, y, b.floor(1) - 0.1], 1));
        }
        let fresh = damage.clone();
        let report = |room: &mut RoomMovement, d: &Damage| {
            let city = d.bytes().to_vec();
            assert_eq!(Damage::read(&city), *d);
            assert!(city.len() <= 512);
            room.tell(&ruin::PiecesReport {
                city,
                ..Default::default()
            });
        };
        report(&mut room, &damage);
        let mut courses = Vec::new();
        b.debris(&damage, |p| courses.push(b.world(p)));
        assert_eq!(courses.len(), 6);
        let peak = courses[2];
        let (u, v) = ((peak.x0 + peak.x1) * 0.5, (peak.y0 + peak.y1) * 0.5);
        let ray = Ray::new([u, v, 1.45], [0., 0., -1.], 1.46).mask(LAYER_PIECE);
        let mut walker = PitState {
            x: u,
            y: y + 0.97,
            travel: super::super::living::LIFT,
            ..Default::default()
        };
        let mut high = 0_f32;
        for _ in 0..36 {
            walker = room.step(
                walker,
                PitInput {
                    my: 127,
                    ..Default::default()
                },
            );
            high = high.max(walker.z);
        }
        assert!((high - peak.top).abs() < 0.01, "{high} {peak:?} {walker:?}");
        for h in [0.78, 0.52, 0.26] {
            let point = room.ground().raycast(&ray).unwrap().point;
            assert!((point[2] - h).abs() < 0.01);
            assert!(damage.strike(&buildings, point, 1));
            assert!(!fresh.same_structure(&damage));
            report(&mut room, &damage);
        }
        assert!(room.ground().raycast(&ray).is_none());
        assert_eq!(room.debris.len(), 3);
        assert!(room.debris.iter().all(|p| p.member == courses[3].member));
        report(&mut room, &Damage::default());
        assert!(room.debris.is_empty());
    }

    #[test]
    fn every_pile_lands_on_the_remaining_slab_and_leaves_the_central_aisle_open() {
        for x in 18..=22 {
            for y in -62..=-58 {
                for b in buildings(DEFAULT_SEED, (x, y)) {
                    for first in 0..=b.floors {
                        let mut damage = Damage::default();
                        damage.mark(b.id(first, COLLAPSED), 3);
                        let mut n = 0;
                        b.debris(&damage, |p| {
                            n += 1;
                            assert!(p.x0 < p.x1 && p.y0 < p.y1 && p.top > p.base);
                            assert!(p.x0 >= DOOR || p.x1 <= -DOOR, "{p:?} {b:?}");
                            assert!(
                                p.x0 > -b.width
                                    && p.x1 < b.width
                                    && p.y0 > -b.depth
                                    && p.y1 < b.depth
                            );
                            if first > 0 {
                                let f = b.stair(first - 1);
                                assert!(
                                    p.x1 <= f.x0
                                        || p.x0 >= f.x1
                                        || p.y0 >= f.start.max(f.end)
                                        || p.y1 <= f.start.min(f.end),
                                    "{b:?} {f:?} {p:?}"
                                );
                            }
                            assert!((b.floor(first)..=b.floor(first) + 0.79).contains(&p.base));
                        });
                        assert_eq!(n, 6);
                    }
                }
            }
        }
    }

    #[test]
    fn broken_joists_drop_the_upper_floors_and_anyone_on_them() {
        let buildings = buildings(DEFAULT_SEED, HUB);
        let hall = buildings.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let [x, y] = hall.point(0., 0.);
        let mut room = RoomMovement::new(context(HUB));
        let mut player = PitState {
            x,
            y,
            z: hall.floor(2),
            ..Default::default()
        };
        let mut damage = Damage::default();
        for _ in 0..3 {
            assert!(damage.strike(&buildings, [x, y, hall.floor(1) - 0.1], 2));
        }
        assert!(hall.standing(&damage, 0) && !hall.covered(&damage, 0));
        assert!(!damage.stands(hall.id(0, FLIGHT)) && damage.stands(hall.id(0, LOFT)));
        room.tell(&super::ruin::PiecesReport {
            city: damage.bytes().to_vec(),
            ..Default::default()
        });
        player.travel = super::super::living::LIFT;
        for _ in 0..110 {
            player = room.step(
                player,
                PitInput {
                    buttons: PitInput::JUMP,
                    ..Default::default()
                },
            );
        }
        assert!(player.z <= 3.36, "{player:?}");
        for _ in 0..90 {
            player = room.step(player, PitInput::default());
        }
        assert!(player.z.abs() < 0.01 && player.grounded());
    }

    #[test]
    fn every_lot_can_be_breached_and_only_the_unsupported_stack_falls() {
        for at in (-2..=2).flat_map(|x| (-2..=2).map(move |y| (HUB.0 + x, HUB.1 + y))) {
            let mut damage = Damage::default();
            let lots = buildings(DEFAULT_SEED, at);
            for b in &lots {
                b.parts(|kind, p| {
                    if matches!(kind, Part::StreetTree | Part::Goods) {
                        // Hitting the display out on the pavement must not
                        // take a section out of the wall behind it.
                        let [x, y] = b.point((p.x0 + p.x1) * 0.5, p.y0);
                        assert!(damage.strike(&lots, [x, y, 0.8], 3));
                        assert!(!damage.stands(p.member));
                        b.walls(0, |_, wall| assert_eq!(damage.grade(wall.member), 0));
                    }
                });
                let mut targets = Vec::new();
                b.walls(0, |_, p| {
                    let p = b.world(p);
                    if p.base == 0. {
                        targets.push(([0.5 * (p.x0 + p.x1), 0.5 * (p.y0 + p.y1), 1.2], p.member));
                    }
                });
                let (first, id) = targets[0];
                assert!(damage.strike(&lots, first, 1));
                assert_eq!(damage.grade(id), 1);
                // No bullet goes through masonry, however many there are.
                for _ in 0..5 {
                    assert!(damage.strike(&lots, first, 0));
                    assert_eq!(damage.grade(id), 2);
                }
                assert!(damage.strike(&lots, first, 2));
                assert!(!damage.stands(id) && b.standing(&damage, 0));
                assert!(!damage.strike(&lots, first, 2));
                for (at, _) in targets {
                    damage.strike(&lots, at, 3);
                }
                b.parts(|_, p| assert!(!damage.stands(p.member)));
                assert!(lots
                    .iter()
                    .filter(|n| n.lot > b.lot)
                    .all(|n| n.standing(&damage, 0)));
                assert_eq!(Damage::read(damage.bytes()), damage);
            }
        }
    }
}
