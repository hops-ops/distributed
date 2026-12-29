//! Ground that leaves the datum. Mountain ranges are ridge lines scattered
//! over the lattice; their height is added to the room's own terrain, so the
//! doorways of one room can lie at different heights.
use super::{cavern::Cave, rubble::Rubble, *};
use std::{cell::OnceCell, rc::Rc};

type Cell = (i32, i32);

/// Rooms along one side of the squares that can each hold a range.
const REGION: i32 = 9;
/// Metres from a crest to the foot of its mountain.
const REACH: f32 = 128.;
/// The mean flank is this steep. The curve of a flank is up to 1.5 times
/// steeper and its spurs add a little, which still leaves it walkable.
const FLANK: f32 = 0.27;
/// Chosen so that no range covers a room the atlas leads to.
const SALT: u32 = 236221;
/// Chosen so that the ranges near the entrance differ.
const ROCK: u32 = 29495;

/// What a mountain is made of, which gives its crags their shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rock {
    /// Weathers into round blocks, piled up between wide joints.
    #[default]
    Granite,
    /// Lies in beds, so its faces are stairs.
    Sandstone,
    /// Splits into leaning sheets.
    Slate,
    /// Stands in six-sided columns.
    Basalt,
}

/// One crest, in metres from the middle of the surveyed room.
#[derive(Clone, Copy)]
struct Ridge {
    from: [f32; 2],
    along: [f32; 2],
    height: f32,
    rock: Rock,
    /// Whether the way over it leads between cliffs.
    pass: bool,
}

impl Ridge {
    fn of(seed: u32, region: Cell, room: Cell) -> Option<Self> {
        let roll = |k| grid::unit(grid::mix(seed, SALT + k, region.0, region.1));
        let height = REACH * FLANK * (0.75 + 0.45 * roll(5));
        // A lower one would only be a hill.
        if roll(0) > 0.36 || height < 30. {
            return None;
        }
        let side = REGION as f32 * ROOM_SIZE;
        let (dx, dy) = RING8[(roll(1) * 8.) as usize % 8];
        let length = 60. + 130. * roll(2);
        // Whole rooms first, so neighbours get the same bits at a shared wall.
        let corner = |region: i32, room: i32| {
            region.wrapping_mul(REGION).wrapping_sub(room) as f32 * ROOM_SIZE
        };
        let middle = [
            corner(region.0, room.0) + (side * (0.2 + 0.6 * roll(3))).round(),
            corner(region.1, room.1) + (side * (0.2 + 0.6 * roll(4))).round(),
        ];
        let kind = grid::mix(seed, ROCK, region.0, region.1);
        Some(Self {
            from: [
                middle[0] - (dx * length * 0.5).round(),
                middle[1] - (dy * length * 0.5).round(),
            ],
            along: [(dx * length).round(), (dy * length).round()],
            height,
            rock: match kind % 4 {
                0 => Rock::Granite,
                1 => Rock::Sandstone,
                2 => Rock::Slate,
                _ => Rock::Basalt,
            },
            pass: (kind >> 8) % 100 < 60,
        })
    }

    /// Whether its foot reaches the surveyed room. The distance from the
    /// room's square to a point along the crest falls, then rises.
    fn touches(&self) -> bool {
        let edge = arena::HALF + PASSAGE;
        let square = |t: f32| {
            let out = |i: usize| ((self.from[i] + self.along[i] * t).abs() - edge).max(0.);
            out(0) * out(0) + out(1) * out(1)
        };
        let (mut a, mut b) = (0., 1.);
        for _ in 0..32 {
            let third = (b - a) / 3.;
            if square(a + third) < square(b - third) {
                b -= third;
            } else {
                a += third;
            }
        }
        square((a + b) / 2.) < REACH * REACH
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let (px, py) = (x - self.from[0], y - self.from[1]);
        let [ax, ay] = self.along;
        let t = ((px * ax + py * ay) / (ax * ax + ay * ay)).clamp(0., 1.);
        let (dx, dy) = (px - ax * t, py - ay * t);
        let d = (dx * dx + dy * dy).sqrt() / REACH;
        if d >= 1. {
            0.
        } else {
            self.height * (1. - ease(d))
        }
    }
}

/// The elevation of the ground around one room.
pub struct Upland {
    seed: u32,
    room: Cell,
    /// Ridges whose slopes reach the room or its passages.
    ridges: Vec<Ridge>,
    /// Caves in the room and its eight neighbours, row by row.
    caves: [Option<Rc<Cave>>; 9],
    /// Whether this is no mountain but the temple's halls.
    temple: bool,
    /// Surveyed when it is first asked for.
    rubble: OnceCell<Rubble>,
}

/// Metres from the nearest line that walls stand on.
fn from_wall(p: f32) -> f32 {
    let p = (p + arena::HALF).rem_euclid(ROOM_SIZE);
    p.min(ROOM_SIZE - p)
}

/// The middle of the basalt column that a place belongs to. Columns are laid
/// out in rows that repeat with the rooms.
pub fn column(x: f32, y: f32) -> [f32; 2] {
    let (wide, deep) = (ROOM_SIZE / COLUMNS[0] as f32, ROOM_SIZE / COLUMNS[1] as f32);
    let row = (y / deep).floor();
    let nearest = |row: f32| {
        let shift = 0.5 * row.rem_euclid(2.);
        // A tie goes the same way in every room, which `round` does not do.
        let at = [
            ((x / wide - shift + 0.5).floor() + shift) * wide,
            row * deep,
        ];
        let (dx, dy) = (x - at[0], y - at[1]);
        (dx * dx + dy * dy, at)
    };
    let (a, b) = (nearest(row), nearest(row + 1.));
    if a.0 <= b.0 {
        a.1
    } else {
        b.1
    }
}
/// Basalt columns to a room, along x and along y.
pub const COLUMNS: [i32; 2] = [32, 40];

/// How far a place belongs to a doorway in a wall across x, and across y. A
/// threshold is level across its doorway.
pub(super) fn threshold(x: f32, y: f32) -> (f32, f32) {
    let from_axis = |p: f32| (p - (p / ROOM_SIZE).round() * ROOM_SIZE).abs();
    let near = |wall: f32, side: f32| {
        (1. - ease((wall - 1.) / 5.)) * (1. - ease((side - DOOR_HALF - 0.5) / 9.))
    };
    (
        near(from_wall(x), from_axis(y)),
        near(from_wall(y), from_axis(x)),
    )
}

impl Upland {
    pub fn new(seed: u32, room: Cell) -> Self {
        let mut upland = Self::bare(seed, room);
        if !upland.ridges.is_empty() {
            upland.caves = std::array::from_fn(|i| {
                let i = i as i32;
                let cell = (
                    room.0.wrapping_add(i % 3 - 1),
                    room.1.wrapping_add(i / 3 - 1),
                );
                Cave::of(seed, cell).map(Rc::new)
            });
        }
        upland
    }

    /// The mountain before any cave is cut into it.
    pub(super) fn bare(seed: u32, room: Cell) -> Self {
        let temple = portal::temple(room);
        let home = (room.0.div_euclid(REGION), room.1.div_euclid(REGION));
        let ridges = (-1..=1)
            .flat_map(|dy| {
                (-1..=1).map(move |dx| (home.0.wrapping_add(dx), home.1.wrapping_add(dy)))
            })
            .filter(|_| !temple)
            .filter_map(|region| Ridge::of(seed, region, room))
            .filter(Ridge::touches)
            .collect();
        Self {
            seed,
            room,
            ridges,
            caves: Default::default(),
            temple,
            rubble: OnceCell::new(),
        }
    }

    /// The cave this room is.
    pub fn cave(&self) -> Option<&Cave> {
        self.caves[4].as_deref()
    }

    /// The cave a place lies in, and the middle of its room.
    pub fn cave_at(&self, x: f32, y: f32) -> Option<(&Cave, [f32; 2])> {
        let owner = |p: f32| ((p + arena::HALF) / ROOM_SIZE).floor();
        let (a, b) = (owner(x), owner(y));
        if a.abs().max(b.abs()) > 1. {
            return None;
        }
        let cave = self.caves[(4. + a + 3. * b) as usize].as_deref()?;
        Some((cave, [a * ROOM_SIZE, b * ROOM_SIZE]))
    }

    /// Whether the room and its passages lie wholly at the datum.
    pub fn level(&self) -> bool {
        self.ridges.is_empty() && !self.temple
    }

    /// Whether the room lies well up a mountain.
    pub fn high(&self) -> bool {
        self.bulk(0., 0.) > 8.
    }

    /// Whether the room lies under a roof of rock.
    pub fn enclosed(&self) -> bool {
        self.temple || self.cave().is_some()
    }

    /// Height of the rock over a place in the room.
    pub fn roof(&self, x: f32, y: f32) -> Option<f32> {
        if self.temple {
            Some(temple::ceiling(x, y))
        } else {
            self.cave().map(|cave| cave.ceiling(x, y))
        }
    }

    /// Metres the ground stands above the datum. A threshold is level across
    /// its doorway and keeps the slope of the path that leads through it.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        if self.temple {
            let local = |p: f32| p - (p / ROOM_SIZE).round() * ROOM_SIZE;
            return temple::ground(local(x), local(y));
        }
        let height = self.slope(x, y);
        if height == 0. {
            return 0.;
        }
        if let Some((cave, [a, b])) = self.cave_at(x, y) {
            return cave.ground(x - a, y - b, height + self.outcrop(x, y));
        }
        let axis = |p: f32| (p / ROOM_SIZE).round() * ROOM_SIZE;
        let (along_x, along_y) = threshold(x, y);
        let level = if along_x > 0. {
            (self.slope(x, axis(y)) - height) * along_x
        } else if along_y > 0. {
            (self.slope(axis(x), y) - height) * along_y
        } else {
            0.
        };
        height + level + self.outcrop(x, y)
    }

    /// The same ground cut into a level terrace under each of the room's
    /// `obstacles`. Terraces end short of the strip that neighbours share.
    pub(super) fn terraced(&self, x: f32, y: f32, obstacles: &[Obstacle]) -> f32 {
        let height = self.at(x, y);
        let inland = ease((arena::HALF - PASSAGE - x.abs().max(y.abs())) / 2.5);
        if height == 0. || inland == 0. || self.enclosed() {
            return height;
        }
        let (mut sum, mut total) = (0., 0.);
        // Trees and boulders stand on the slope as it is.
        for o in obstacles.iter().filter(|o| !matches!(o.look, 1 | 2)) {
            let d = ((x - o.x) * (x - o.x) + (y - o.y) * (y - o.y)).sqrt() - o.r - 0.4;
            // Give the pad and its interpolation margin priority over
            // neighbouring terraces. Fade back to the ordinary blend
            // over the next metre so the approach stays continuous.
            let blend = ease(d - 0.2);
            if blend == 0. {
                return height + inland * (self.at(o.x, o.y) - height);
            }
            let weight = (1. - ease(d / (2. * o.r + 2.))) / blend;
            if weight > 0. {
                sum += weight * (self.at(o.x, o.y) - height);
                total += weight;
            }
        }
        height + inland * sum / total.max(1.)
    }

    /// The mountain alone, before any doorway levels it.
    pub fn mountain(&self, x: f32, y: f32) -> f32 {
        self.slope(x, y) + self.outcrop(x, y)
    }

    /// Height of the bare rock over the slope at a place.
    pub fn crag(&self, x: f32, y: f32) -> f32 {
        if self.cave_at(x, y).is_some() {
            return 0.;
        }
        self.outcrop(x, y)
    }

    /// How much broken rock lies at a place in the room, 0 to 1.
    pub fn rubble(&self, x: f32, y: f32) -> f32 {
        if self.level() || self.enclosed() {
            return 0.;
        }
        // It comes down in fans.
        let fray = 2.8 * self.noise(x, y, 15, 4);
        self.rubble.get_or_init(|| Rubble::new(self)).at(x, y, fray)
    }

    /// The rock that shows at a place.
    pub fn rock(&self, x: f32, y: f32) -> Rock {
        let tallest = |a: (f32, Rock), b: (f32, Rock)| if b.0 > a.0 { b } else { a };
        self.ridges
            .iter()
            .map(|r| (r.at(x, y), r.rock))
            .fold((0., Rock::default()), tallest)
            .1
    }

    /// The mountain without its bare rock.
    fn slope(&self, x: f32, y: f32) -> f32 {
        let bulk = self.bulk(x, y);
        if bulk == 0. {
            return 0.;
        }
        // Spurs and hollows, growing with the height of the slope.
        let swell = (bulk / 9.).min(1.);
        bulk + swell * (4. * self.noise(x, y, 8, 32) + 1.6 * self.noise(x, y, 9, 16))
    }

    fn bulk(&self, x: f32, y: f32) -> f32 {
        self.ridges.iter().map(|r| r.at(x, y)).fold(0., f32::max)
    }

    fn outcrop(&self, x: f32, y: f32) -> f32 {
        if self.ridges.is_empty() {
            return 0.;
        }
        let rock = self.rock(x, y);
        let [x, y] = if rock == Rock::Basalt {
            column(x, y)
        } else {
            [x, y]
        };
        let face = self
            .crags(x, y)
            .max(self.cliffs(x, y))
            .max(self.buttress(x, y));
        if face <= 0. {
            return 0.;
        }
        // Beds of harder rock stand out as ledges.
        let ledges = |rise: f32, sharp: f32| {
            let bed = face / rise;
            let step = bed - bed.floor();
            (ease(step * sharp - (sharp - 1.) / 2.) - step) * rise
        };
        let broken = match rock {
            Rock::Granite => {
                // Eight blocks to a room. The joints bend from block to block.
                let across = |p: f32, salt: u32| {
                    let block = p.rem_euclid(ROOM_SIZE) / 5. + 0.9 * self.noise(x, y, salt, 8);
                    let off = 2. * (block - block.floor()) - 1.;
                    off * off * off * off
                };
                let round = 1. - (across(x, 13) + across(y, 20)).min(1.);
                2.1 * round - 1.2 + 0.6 * ledges(3.4, 1.5) + 0.7 * self.noise(x, y, 14, 4)
            }
            Rock::Sandstone => ledges(1.9, 2.6) + 0.5 * self.noise(x, y, 14, 8),
            Rock::Slate => {
                // The sheets run on from room to room.
                let [u, v] = [x, y].map(|p| p.rem_euclid(ROOM_SIZE));
                let sheet = (14. * u + 7. * v) / ROOM_SIZE + 1.1 * self.noise(x, y, 13, 8);
                1.9 * (sheet - sheet.floor() - 0.5) + 0.8 * self.noise(x, y, 14, 4)
            }
            Rock::Basalt => 1.7 * self.noise(x, y, 14, 1),
        };
        (face + broken * (face / 2.).min(1.)).max(0.)
    }

    /// One crag rises where four rooms meet, so that the way from door to
    /// door leads between them: a tall angular block and a lower shoulder.
    fn crags(&self, x: f32, y: f32) -> f32 {
        let corner = |p: f32| (p / ROOM_SIZE).floor();
        let (a, b) = (corner(x), corner(y));
        let from = |p: f32, corner: f32| p - (corner + 0.5) * ROOM_SIZE;
        let (dx, dy) = (from(x, a), from(y, b));
        let bulk = self.bulk(x, y);
        if bulk == 0. || dx * dx + dy * dy > 13. * 13. {
            return 0.;
        }
        let key = grid::mix(
            self.seed,
            SALT + 10,
            self.room.0.wrapping_add(a as i32),
            self.room.1.wrapping_add(b as i32),
        );
        let roll = |k: u32| grid::unit(grid::hash32(key ^ k.wrapping_mul(0x9e37_79b9)));
        // Metres inside the nearest of eight upright faces.
        let block = |k: u32, radius: f32| {
            let out = |(i, &(u, v)): (usize, &(f32, f32))| {
                dx * u + dy * v - radius * (0.72 + 0.42 * roll(k + i as u32))
            };
            -RING8
                .iter()
                .enumerate()
                .map(out)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        let rough = 1.1 * self.noise(x, y, 11, 8) + 0.9 * self.noise(x, y, 12, 4);
        let radius = 6.2 + 3.4 * roll(1);
        let height = (bulk / 10.).min(1.) * (4. + 9. * roll(2));
        let lean = 1. + (dx * (roll(3) - 0.5) + dy * (roll(4) - 0.5)) * 0.07;
        let tall = height * lean * ease((block(5, radius) + rough) / 3.4);
        let shoulder =
            height * (0.3 + 0.3 * roll(13)) * ease((block(14, radius + 1.6) + rough) / 2.2);
        tall.max(shoulder)
    }

    /// The rock around a cave spreads towards its foot, except at the doors.
    fn buttress(&self, x: f32, y: f32) -> f32 {
        let from = |(i, _): (usize, &Option<Rc<Cave>>)| {
            let (a, b) = ((i % 3) as f32 - 1., (i / 3) as f32 - 1.);
            let (dx, dy) = ((x - a * ROOM_SIZE).abs(), (y - b * ROOM_SIZE).abs());
            let out = (dx.max(dy) - arena::HALF).max(0.);
            let beside = dx.min(dy) - DOOR_HALF - 0.8;
            (out, beside)
        };
        let spread = |(out, beside): (f32, f32)| {
            if out > 9. {
                return 0.;
            }
            let reach = 3.4 + 7.5 * self.noise(x, y, 19, 8) + 2.2 * self.noise(x, y, 12, 4);
            6.5 * ease((reach - out) / 3.6) * ease(beside / 4.5)
        };
        let caves = self.caves.iter().enumerate().filter(|(_, c)| c.is_some());
        caves.map(from).map(spread).fold(0., f32::max)
    }

    /// The walls of a pass. Rock fills the land between the lines that join
    /// the doors. These wind on their way and widen where they cross.
    fn cliffs(&self, x: f32, y: f32) -> f32 {
        let passes = self.ridges.iter().filter(|r| r.pass);
        let over = passes.map(|r| r.at(x, y)).fold(0., f32::max);
        if over <= 9. {
            return 0.;
        }
        let axis = |p: f32| (p / ROOM_SIZE).round() * ROOM_SIZE;
        let (ax, ay) = (axis(x), axis(y));
        let bend = |along: f32| 9. * ease((from_wall(along) - 2.) / 8.);
        let (dx, dy) = (x - ax, y - ay);
        let beside = (dx - bend(y) * self.noise(ax, y, 15, 16))
            .abs()
            .min((dy - bend(x) * self.noise(x, ay, 16, 16)).abs());
        let rough = 1.5 * self.noise(x, y, 11, 8) + 1.1 * self.noise(x, y, 12, 4);
        let inside = (beside - 4.7).min((dx * dx + dy * dy).sqrt() - 8.2) + rough;
        let height = ease((over - 9.) / 9.)
            * (11.5 + 11. * self.noise(x, y, 17, 32) + 6. * self.noise(x, y, 18, 8));
        (height * ease(inside / 2.8)).max(0.38 * height * ease((inside + 1.3) / 1.7))
    }

    /// Smooth noise about zero, the same for every room that samples a place.
    fn noise(&self, x: f32, y: f32, salt: u32, spacing: i32) -> f32 {
        let owner = |p: f32| ((p + arena::HALF) / ROOM_SIZE).floor() as i32;
        let local =
            |p: f32, o: i32| (p - o as f32 * ROOM_SIZE + arena::HALF) * (grid::CELL / ROOM_SIZE);
        let (a, b) = (owner(x), owner(y));
        let cell = (self.room.0.wrapping_add(a), self.room.1.wrapping_add(b));
        grid::noise(
            self.seed,
            SALT + salt,
            cell,
            (local(x, a), local(y, b)),
            spacing,
        ) - 0.5
    }

    /// Whether a crag stands within `r` of a place.
    pub(super) fn craggy(&self, x: f32, y: f32, r: f32) -> bool {
        !self.level()
            && RING8
                .iter()
                .chain(&[(0., 0.)])
                .any(|(dx, dy)| self.crag(x + dx * r, y + dy * r) > 0.4)
    }
}

type Kept = Option<((u32, i32, i32), Rc<Upland>)>;
thread_local! {
    static KEPT: RefCell<[Kept; 256]> = const { RefCell::new([const { None }; 256]) };
}

/// The elevation around a room, kept for the many samples of one survey.
pub fn upland(seed: u32, room: Cell) -> Rc<Upland> {
    let key = (seed, room.0, room.1);
    let index = (room.0.rem_euclid(16) + 16 * room.1.rem_euclid(16)) as usize;
    KEPT.with_borrow_mut(|kept| match &kept[index] {
        Some((found, upland)) if *found == key => Rc::clone(upland),
        _ => {
            let upland = Rc::new(Upland::new(seed, room));
            kept[index] = Some((key, Rc::clone(&upland)));
            upland
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places outside those that the atlas and other tests lead to.
    const ATLAS: [Cell; 27] = [
        (4, 20),
        (4, 21),
        (4, 22),
        (-22, 15),
        (10, -17),
        (-8, 0),
        (-1, 5),
        (-11, -12),
        (-12, 18),
        (-16, 16),
        (-16, 29),
        (-18, 10),
        (-4, -5),
        (-4, 11),
        (-6, 0),
        (-7, 2),
        (-88, -94),
        (-9, -11),
        (-9, -16),
        (0, -10),
        (0, -7),
        (10, -7),
        (2, -7),
        (22, -16),
        (4, -17),
        (6, -8),
        (7, 3),
    ];

    /// Rooms of the range that begins seven rooms east of the entrance.
    fn range() -> impl Iterator<Item = Cell> {
        (-9..=2).flat_map(|y| (6..=16).map(move |x| (x, y)))
    }

    #[test]
    fn a_range_rises_near_the_entrance_and_spares_the_country_around_it() {
        let top = range()
            .map(|room| upland(DEFAULT_SEED, room).mountain(0., 0.))
            .fold(0., f32::max);
        assert!((30. ..60.).contains(&top), "{top}");
        let near = (-4..=4).flat_map(|y| (-4..=4).map(move |x| (x, y)));
        for room in near.chain(ATLAS) {
            assert!(
                upland(DEFAULT_SEED, room).level(),
                "pit.{}.{}",
                room.0,
                room.1
            );
        }
    }

    #[test]
    fn neighbours_agree_on_the_ground_they_share() {
        let mut uneven = 0;
        for room in range() {
            let here = room_ground(DEFAULT_SEED, room);
            let east = room_ground(DEFAULT_SEED, (room.0 + 1, room.1));
            let north = room_ground(DEFAULT_SEED, (room.0, room.1 + 1));
            for i in -39..=39 {
                let along = i as f32 * 0.5;
                for across in [-1.5, 0., 1.5] {
                    // A level room at the foot can have a trench.
                    let same = |other: &Colliders, a, b| {
                        let height = |ground: &Colliders, p| {
                            ground.ground_at(p, GROUND_MASK).map(|g| g.height)
                        };
                        if let (Some(a), Some(b)) = (height(&here, a), height(other, b)) {
                            assert_eq!(a, b, "pit.{}.{} {across} {along}", room.0, room.1);
                        }
                    };
                    let (out, back) = (across + arena::HALF, across - arena::HALF);
                    same(&east, [out, along], [back, along]);
                    same(&north, [along, out], [along, back]);
                }
            }
            let doors = DOORWAYS.map(|(_, (dx, dy))| {
                upland(DEFAULT_SEED, room).at(dx as f32 * arena::HALF, dy as f32 * arena::HALF)
            });
            let spread = doors.iter().fold(0_f32, |m, d| m.max((d - doors[0]).abs()));
            uneven += usize::from(spread > 3.);
        }
        assert!(
            uneven > 20,
            "{uneven} rooms have doorways at different heights"
        );
    }

    /// Every doorway, spawn point and mob home of a mountain room is
    /// reached on foot from its east door.
    #[test]
    fn mountain_rooms_are_climbed_on_foot() {
        let mut climbed = 0;
        for room in range().filter(|&room| !upland(DEFAULT_SEED, room).level()) {
            climbed += 1;
            let ground = room_ground(DEFAULT_SEED, room);
            let layout = pit_room(&PitRoomContext {
                seed: DEFAULT_SEED,
                x: room.0,
                y: room.1,
            });
            assert!(
                layout.ramps.is_empty() && layout.platforms.is_empty() && layout.holes.is_empty()
            );
            const N: usize = 81;
            let at = |i: usize| i as f32 * 0.5 - arena::HALF;
            let open = |i: usize, j: usize| {
                let (x, y) = (at(i), at(j));
                ground
                    .ground_at([x, y], GROUND_MASK)
                    .is_some_and(|g| collide::walkable(g.normal))
                    && layout
                        .obstacles
                        .iter()
                        .all(|o| (o.x - x).hypot(o.y - y) > o.r + arena::PLAYER_RADIUS)
            };
            let cell = |v: f32| (((v + arena::HALF) * 2.).round() as usize).min(N - 1);
            let mut seen = vec![false; N * N];
            let mut queue = vec![(cell(19.5), cell(0.))];
            while let Some((i, j)) = queue.pop() {
                if seen[i + j * N] || !open(i, j) {
                    continue;
                }
                seen[i + j * N] = true;
                for (a, b) in [
                    (i.wrapping_sub(1), j),
                    (i + 1, j),
                    (i, j.wrapping_sub(1)),
                    (i, j + 1),
                ] {
                    if a < N && b < N {
                        queue.push((a, b));
                    }
                }
            }
            let doors = [(19.5, 0.), (-19.5, 0.), (0., 19.5), (0., -19.5)];
            let homes = layout.mobs.iter().map(|m| (m.x, m.y));
            for (x, y) in doors
                .into_iter()
                .chain(KEEP.map(|k| (k.0, k.1)))
                .chain(homes)
            {
                let near = [(0., 0.), (1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
                    .iter()
                    .any(|(dx, dy)| seen[cell(x + dx) + cell(y + dy) * N]);
                assert!(near, "pit.{}.{}: {x},{y} is cut off", room.0, room.1);
            }
        }
        assert!(climbed > 40, "{climbed}");
    }

    #[test]
    fn a_running_jump_clears_a_wall_and_a_walk_does_not() {
        // One room at the datum and one on the mountain.
        let walled = |&(x, y): &Cell| {
            !upland(DEFAULT_SEED, (x, y)).level() && open_sides(DEFAULT_SEED, (x, y)) & 1 == 0
        };
        let slope = range().find(walled).unwrap();
        for room in [(1, 0), slope] {
            let ground = room_ground(DEFAULT_SEED, room);
            let open = open_sides(DEFAULT_SEED, room);
            // Clear of the doorway, the corner posts and the water.
            let lane = (8..=34)
                .map(|i| i as f32 * 0.5)
                .find(|&y| {
                    [16., 18., 20., 21.].iter().all(|&x| {
                        ground
                            .ground_at([x, y], GROUND_MASK)
                            .is_some_and(|g| collide::walkable(g.normal) && g.height > -0.3)
                    })
                })
                .unwrap();
            let start = canonicalize(PitState {
                x: 16.,
                y: lane,
                z: ground.ground_at([16., lane], GROUND_MASK).unwrap().height,
                ..PitState::default()
            });
            let run = |jump: bool| {
                let mut s = start;
                for _ in 0..90 {
                    let near = s.x > 18.4;
                    let buttons = if jump && near { PitInput::JUMP } else { 0 };
                    s = step_among(
                        s,
                        PitInput {
                            mx: 127,
                            buttons,
                            ..PitInput::default()
                        },
                        &[],
                        &ground,
                        open,
                    );
                    if crossing(s.x, s.y).is_some() {
                        break;
                    }
                }
                s
            };
            let walked = run(false);
            assert!(
                walked.x <= arena::HALF - arena::PLAYER_RADIUS + SLACK,
                "{walked:?}"
            );
            let jumped = run(true);
            assert_eq!(crossing(jumped.x, jumped.y), Some((1, 0)), "{jumped:?}");
            assert!((jumped.y - lane).abs() < 0.5, "{jumped:?}");
            assert!(admissible(&into_neighbour((1, 0), jumped)));
        }
    }
}
