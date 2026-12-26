//! Caves cut into the mountains. A cave takes up one whole room: its four
//! doorways keep the heights the mountain gives them and open on a ledge that
//! joins them, and stairs along the cliff lead down to a sunken floor. The
//! rock around it is ground like any other. Only the roof is not, because no
//! step or shot of the rules comes near it.
use super::{upland::Upland, *};

/// The ledge is this high over the floor at its lowest doorway.
const DEPTH: f32 = 6.5;
/// Half the width of the pit, out to the foot of the ledge.
const PIT: f32 = 12.2;
/// Inner edge of the stairs, along two sides of the pit.
const TREAD: f32 = 9.4;
/// Half the length of a flight.
const FLIGHT: f32 = 10.;
/// Where the rock around the ledge begins and where its top is reached.
const LEDGE: f32 = 15.6;
/// The rock stands this high over the ledge, a little above the roof's edge.
const RIM: f32 = 8.6;
/// Chosen so that the first range east of the entrance has one of each kind.
const SALT: u32 = 271987;

/// One flight of stairs down the inside of the pit.
#[derive(Clone, Copy, Debug)]
pub struct Stair {
    /// Whether it runs along x, on the side of the pit with this sign.
    pub along_x: bool,
    pub side: f32,
    /// The end of the run it starts from.
    pub start: f32,
    pub top: f32,
}

pub struct Cave {
    seed: u32,
    room: (i32, i32),
    /// The ledge: its height at the middle, slope along x and y, and the
    /// bend that takes it through all four doorways.
    pub plane: [f32; 4],
    pub floor: f32,
    pub stairs: Vec<Stair>,
}

impl Cave {
    /// The cave in a room, if there is one.
    pub(super) fn of(seed: u32, room: (i32, i32)) -> Option<Self> {
        let chosen = |x: i32, y: i32| grid::mix(seed, SALT, x, y).is_multiple_of(3);
        let (x, y) = room;
        // Two caves never share a wall.
        if !chosen(x, y)
            || chosen(x.wrapping_sub(1), y)
            || chosen(x, y.wrapping_sub(1))
            || boss_room(seed, hood_of(room)) == room
        {
            return None;
        }
        let slope = Upland::bare(seed, room);
        let [e, w, n, s] = [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)]
            .map(|(dx, dy): (f32, f32)| slope.mountain(dx * arena::HALF, dy * arena::HALF));
        let lowest = e.min(w).min(n).min(s);
        let highest = e.max(w).max(n).max(s);
        // The floor stays clear of the water table, and the high side in reach.
        if lowest < DEPTH + 1.5 || highest - lowest > 14. {
            return None;
        }
        let mut cave = Self {
            seed,
            room,
            plane: [
                (e + w + n + s) / 4.,
                (e - w) / ROOM_SIZE,
                (n - s) / ROOM_SIZE,
                (e + w - n - s) / 4.,
            ],
            floor: lowest - DEPTH,
            stairs: Vec::new(),
        };
        // A flight starts from the lower end of its side.
        let flights = |along_x: bool| {
            [-1., 1.].map(|side: f32| {
                let top = |start: f32| {
                    let (u, v) = (start * (FLIGHT + 1.5), side * 11.);
                    if along_x {
                        cave.ledge(u, v)
                    } else {
                        cave.ledge(v, u)
                    }
                };
                let start = if top(-1.) < top(1.) { -1. } else { 1. };
                Stair {
                    along_x,
                    side,
                    start,
                    top: top(start),
                }
            })
        };
        let steepest = |pair: &[Stair; 2]| pair[0].top.max(pair[1].top);
        let (a, b) = (flights(true), flights(false));
        let pair = if steepest(&a) < steepest(&b) { a } else { b };
        cave.stairs = pair
            .into_iter()
            .filter(|s| s.top - cave.floor < 0.75 * 2. * FLIGHT)
            .collect();
        (!cave.stairs.is_empty()).then_some(cave)
    }

    /// Height of the ledge and of the slope it is cut from.
    pub fn ledge(&self, x: f32, y: f32) -> f32 {
        let [middle, east, north, bend] = self.plane;
        let half = arena::HALF;
        let height =
            |x: f32, y: f32| middle + x * east + y * north + bend * (x * x - y * y) / (half * half);
        let slope = height(x, y);
        let (along_x, along_y) = upland::threshold(x, y);
        if along_x > 0. {
            slope + (height(x, 0.) - slope) * along_x
        } else if along_y > 0. {
            slope + (height(0., y) - slope) * along_y
        } else {
            slope
        }
    }

    /// Height of the ground, and `mountain` outside the rock around the cave.
    pub(super) fn ground(&self, x: f32, y: f32, mountain: f32) -> f32 {
        let ledge = self.ledge(x, y);
        let (ax, ay) = (x.abs(), y.abs());
        let square = ax.max(ay);
        let (x2, y2) = (x * x, y * y);
        let round = (x2 * x2 + y2 * y2).sqrt().sqrt();
        let rough = self.noise(x, y, 1, 4);
        // The rock around the ledge, open at the doorways.
        let beside = ax.min(ay) - DOOR_HALF - 0.4;
        let gap = ease((beside + 0.5 * rough) / 1.1);
        let edge = square.max(0.87 * round);
        let inner = ease((edge - LEDGE + 0.9 * rough) / 1.1) * gap;
        // The far face is flush with the wall at a doorway and recedes from it.
        let outer = 1.4 * (self.noise(x, y, 2, 8) + 0.5) * ease((beside - 1.) / 6.);
        let face = ease((arena::HALF - 0.1 - edge - outer) / 1.1);
        let peaks = self.noise(x, y, 10, 8).max(0.);
        let top = ledge + RIM + 1.6 * self.noise(x, y, 3, 8) + 7. * peaks;
        if edge > LEDGE + 1.2 {
            // Down its far side to the open slope.
            let slope = ledge + (mountain.max(ledge) - ledge) * gap;
            return slope + (top - slope).max(0.) * inner * face;
        }
        let shelf = ledge + 0.5 * self.noise(x, y, 4, 8) * gap;
        let floor = self.floor + 0.35 * self.noise(x, y, 5, 4);
        let wall = ease((round - PIT + 1.2 * self.noise(x, y, 6, 8)) / 1.1);
        let mut height = floor + (shelf - floor) * wall;
        for stair in &self.stairs {
            let (u, v) = if stair.along_x { (x, y) } else { (y, x) };
            let v = v * stair.side;
            if v >= TREAD && u * stair.start > -FLIGHT {
                height = height.max(self.step(stair, u));
            }
        }
        height + (top - height) * inner
    }

    /// Height of a flight at a place along its run.
    pub fn step(&self, stair: &Stair, u: f32) -> f32 {
        let down = ((FLIGHT - u * stair.start) / (2. * FLIGHT)).clamp(0., 1.);
        stair.top + (self.floor - stair.top) * down
    }

    /// The strip across its run that a flight takes up, from the pit out.
    pub const STAIR: [f32; 2] = [TREAD, PIT];
    /// Half the length of a flight.
    pub const FLIGHT: f32 = FLIGHT;

    /// Height of the rock overhead.
    pub fn ceiling(&self, x: f32, y: f32) -> f32 {
        let out = x.abs().max(y.abs()) / arena::HALF;
        self.ledge(x, y) + 6.2 + 1.4 * (1. - out * out) + 1.5 * self.noise(x, y, 7, 4)
    }

    /// Whether it is drawn in neon. The others are grown over with crystal.
    pub fn neon(&self) -> bool {
        grid::mix(self.seed, SALT + 8, self.room.0, self.room.1) & 1 == 0
    }

    /// Fire bowls on the ledge, stalagmites, and a crystal in most caves.
    pub(super) fn obstacles(&self) -> Vec<Obstacle> {
        let mut placed: Vec<Obstacle> = [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
            .map(|(x, y): (f32, f32)| Obstacle {
                x: 12.6 * x,
                y: 12.6 * y,
                r: 0.6,
                look: 0,
            })
            .into();
        if !self.neon() {
            placed.push(Obstacle {
                x: 0.,
                y: 0.,
                r: 1.5,
                look: 3,
            });
        }
        let mut keep = KEEP.to_vec();
        for m in mob_slots(self.seed, self.room) {
            keep.push((m.x, m.y, 0.8 + GAP));
        }
        let key = grid::mix(self.seed, SALT + 9, self.room.0, self.room.1);
        for i in 0..30u32 {
            let roll =
                |k: u32| grid::unit(grid::hash32(key ^ (3 * i + k).wrapping_mul(0x9e37_79b9)));
            let spot = |k| (2. * roll(k) - 1.) * (TREAD - 1.2);
            let (x, y, r) = (spot(0), spot(1), 0.4 + 0.35 * roll(2));
            if placed.len() < 14 && fits(x, y, r, &keep, &placed) {
                placed.push(Obstacle { x, y, r, look: 1 });
            }
        }
        placed
    }

    /// Smooth noise about zero over the room, finer for a smaller `spacing`.
    pub fn noise(&self, x: f32, y: f32, salt: u32, spacing: i32) -> f32 {
        let at = |p: f32| (p + arena::HALF) * (grid::CELL / ROOM_SIZE);
        grid::noise(self.seed, SALT + salt, self.room, (at(x), at(y)), spacing) - 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::upland::upland;

    fn caves() -> Vec<(i32, i32)> {
        (-5..=1)
            .flat_map(|y| (7..=16).map(move |x| (x, y)))
            .filter(|&room| upland(DEFAULT_SEED, room).cave().is_some())
            .collect()
    }

    #[test]
    fn the_first_range_has_a_cave_of_each_kind() {
        let neon = |x, y| upland(DEFAULT_SEED, (x, y)).cave().map(Cave::neon);
        assert_eq!(neon(9, -1), Some(false));
        assert_eq!(neon(10, -2), Some(true));
        for room in caves() {
            let next = (room.0 + 1, room.1);
            assert!(upland(DEFAULT_SEED, next).cave().is_none());
        }
    }

    /// Whoever walks in stays between the rock walls until the next doorway,
    /// under a roof that leaves room for a jump.
    #[test]
    fn a_cave_is_left_only_through_its_doorways() {
        for room in caves() {
            let ground = room_ground(DEFAULT_SEED, room);
            let upland = upland(DEFAULT_SEED, room);
            let cave = upland.cave().unwrap();
            let height = |i: usize, j: usize| {
                let at = |i: usize| i as f32 * 0.5 - arena::HALF;
                let found = ground.ground_at([at(i), at(j)], GROUND_MASK)?;
                collide::walkable(found.normal).then_some((at(i), at(j), found.height))
            };
            const N: usize = 81;
            let mut seen = vec![false; N * N];
            let mut queue = vec![(N / 2, N / 2)];
            let (mut low, mut doors) = (f32::MAX, 0);
            while let Some((i, j)) = queue.pop() {
                // The wall stands on the outermost row.
                let inside = 1..N - 1;
                if !inside.contains(&i) || !inside.contains(&j) || seen[i + j * N] {
                    continue;
                }
                seen[i + j * N] = true;
                let Some((x, y, z)) = height(i, j) else {
                    continue;
                };
                low = low.min(z);
                if x.abs().max(y.abs()) > 18.5 {
                    let beside = x.abs().min(y.abs());
                    assert!(beside < DOOR_HALF + 1., "{room:?}: out at {x}, {y}");
                    doors += usize::from(beside == 0. && x.abs().max(y.abs()) == 19.);
                } else {
                    let room_above = cave.ceiling(x, y) - z;
                    assert!(room_above > 4.5, "{room:?}: {room_above} at {x}, {y}");
                }
                queue.extend([
                    (i + 1, j),
                    (i.wrapping_sub(1), j),
                    (i, j + 1),
                    (i, j.wrapping_sub(1)),
                ]);
            }
            assert_eq!(doors, 4, "{room:?}");
            assert!((low - cave.floor).abs() < 0.3, "{room:?}: {low}");
        }
    }

    /// In at the south doorway, along the rock, down a flight and back up it,
    /// each leg with the stick held one way.
    #[test]
    fn the_rock_turns_a_walker_along_the_ledge_and_the_stairs() {
        type Until = fn(&PitState) -> bool;
        const N: (i8, i8) = (0, 127);
        const S: (i8, i8) = (0, -127);
        const E: (i8, i8) = (127, 0);
        const W: (i8, i8) = (-127, 0);
        let room = (9, -1);
        let ground = room_ground(DEFAULT_SEED, room);
        let upland = upland(DEFAULT_SEED, room);
        let floor = upland.cave().unwrap().floor;
        let columns: Vec<_> = room_obstacles(DEFAULT_SEED, room).1;
        let columns: Vec<_> = columns.iter().map(|o| (o.x, o.y, o.r)).collect();
        let open = open_sides(DEFAULT_SEED, room);
        let mut s = PitState {
            y: -18.,
            z: upland.at(0., -18.),
            ..PitState::default()
        };
        let legs: [((i8, i8), Until); 7] = [
            (N, |s| s.y > -14.5),
            (E, |s| s.x > 14.2),
            (N, |s| s.y > 11.),
            (W, |s| s.x < 10.9),
            (S, |s| s.y < -9.),
            (N, |s| s.y > 11.),
            (E, |s| s.x > 14.),
        ];
        for (leg, ((mx, my), there)) in legs.into_iter().enumerate() {
            for _ in 0..240 {
                if there(&s) {
                    break;
                }
                let input = PitInput {
                    mx,
                    my,
                    ..PitInput::default()
                };
                s = step_among(s, input, &columns, &ground, open);
            }
            assert!(there(&s), "leg {leg}: {s:?}");
            assert_eq!(leg == 4, s.z < floor + 1., "leg {leg}: {s:?}");
        }
    }
}
